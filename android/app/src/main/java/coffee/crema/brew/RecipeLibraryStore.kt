package coffee.crema.brew

import coffee.crema.core.BrewRecipe
import coffee.crema.core.CustomBrewMethod
import coffee.crema.core.DrinkProfiles
import coffee.crema.core.PickerLayout
import coffee.crema.core.PickerRole
import coffee.crema.core.RecipeLibraryQuery
import coffee.crema.core.RecipeLibraryView
import coffee.crema.core.RecipePickerView
import coffee.crema.core.defaultBuiltinRecipeId
import coffee.crema.core.newRecipeId
import coffee.crema.core.recipeCall
import coffee.crema.diag.DiagLog
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SafeLoad
import coffee.crema.persist.StoreHealth
import coffee.crema.persist.Stores
import coffee.crema.persist.eraseStore
import coffee.crema.persist.inSaveOrder
import coffee.crema.persist.loadStore
import coffee.crema.persist.saveStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import java.io.File

/**
 * The guided-brew recipe library on the unified store (recipes-unified §8,
 * slice R12): Android's twin of the web's `RecipeStore` (#1046).
 *
 * **Files** (all through [SafeFile], so a damaged one is kept aside and an
 * unreadable one refuses writes, as every store's does):
 * - `recipes.json` ([LIBRARY_FILE]): the library, a list of opaque rows only
 *   the core reads. The commit point of the migration.
 * - `recipe-meta.json` ([META_FILE]): `builtinLastUsedAt` (built-in id →
 *   when it was last used here; built-ins are never stored, #930),
 *   `builtinPins` (built-in id → `pinRank`, the favorites among them, X108)
 *   and the hidden built-in ids. Device-local organisation.
 * - `brew-methods.json` ([METHODS_FILE]): the user's own brewing methods.
 *   They rode in the old envelope; they move to their own file because the
 *   old file is never written again. Absent, it is seeded once from the old
 *   envelope.
 * - `recipe-notice.json` ([NOTICE_FILE]): `{count}`, the migration notice
 *   still to show; deleted when dismissed.
 *
 * **The migration** (`recipe_store_load` through `recipeCall`, the same
 * rules as the web's loader):
 * - The old `brew-recipes.json` ([RecipeFileStore]) is never written or
 *   removed. It is read only while `recipes.json` doesn't exist.
 * - Nothing migrates from a store that can't be read. A damaged file (new or
 *   old) is kept aside and the load runs again; an unreadable one freezes
 *   the library for the session, so no write can hide rows it couldn't read.
 * - Verified before it is written: the library to write is loaded again as
 *   the new store and must need no further write, keep every id (less the
 *   core's legacy cleanup) and keep the row count.
 * - `recipe-meta.json` is written first and `recipes.json` last: once the
 *   library exists the old store is never read again, so the built-in times
 *   (the only record of a pointer at a built-in) must already be there.
 * - Each write is read back. Loading what was written asks for no write.
 * - A migration that can't write keeps the library in memory and writes it
 *   whole at the next change, built-in times first.
 *
 * **Today's screens** keep `BrewRecipe` through core projections:
 * `recipe_legacy_views` (a row as `BrewRecipe` only when it can be shown
 * whole), `recipe_from_legacy` (refuses to save over a row holding more),
 * `recipe_row_set` (`lastUsedAt` / `deletedAt` / `pinRank` only). A row they can't show
 * whole is kept, never offered, and written back unchanged.
 *
 * **Defaults**: a method's default is its most recently used recipe (a row's
 * `lastUsedAt`, or a built-in's time), else its default built-in. No
 * per-method pointer is stored.
 *
 * Reads are in memory and cheap; every change updates memory at once and
 * queues its write (in call order, after any write already queued). The
 * core is the injectable [core] so the rules are testable with a core that
 * misbehaves.
 */
class RecipeLibraryStore(
    private val dir: File,
    private val scope: CoroutineScope,
    private val core: (String, String) -> String = ::recipeCall,
    private val clock: () -> Long = System::currentTimeMillis,
    private val newId: () -> String = ::newRecipeId,
    private val defaultBuiltinId: (String) -> String? = ::defaultBuiltinRecipeId,
    /** The bundled, read-only built-ins (the core's catalogue). */
    val builtins: List<BrewRecipe> = BUILTIN_BREW_RECIPES,
    /** The profiles a built-in drink's shot can use now: the active bag's, and Brew's. */
    private val drinkProfiles: () -> DrinkProfiles = { DrinkProfiles() },
) {
    val libraryFile = File(dir, LIBRARY_FILE)
    val metaFile = File(dir, META_FILE)
    val methodsFile = File(dir, METHODS_FILE)
    val noticeFile = File(dir, NOTICE_FILE)
    private val old = RecipeFileStore(dir)

    /** The built-in drinks' ids (#1488): the same whatever profile their shot has. */
    private val drinkIds: Set<String> by lazy { readDrinks(DrinkProfiles()).mapNotNullTo(HashSet(), ::idOf) }
    private val builtinIds: Set<String> = builtins.mapTo(HashSet()) { it.id }

    /** One stored row as today's screens read it (core `recipe_legacy_views`). */
    @Serializable
    data class LegacyRow(
        val id: String? = null,
        val name: String? = null,
        val method: String? = null,
        /** The row as a `BrewRecipe`; null when it can't be shown whole. */
        val recipe: BrewRecipe? = null,
        val pinRank: Long? = null,
        val lastUsedAt: Long? = null,
        val updatedAt: Long? = null,
        val deletedAt: Long? = null,
        /** A row this build keeps opaque. */
        val opaque: Boolean = false,
        /** Why an opaque row can't be made, for its card. */
        val unusable: String? = null,
    )

    /** The rows and their views, replaced together. */
    private class Lib(val rows: List<JsonElement>, val views: List<LegacyRow>)

    @Volatile private var lib = Lib(emptyList(), emptyList())
    @Volatile private var builtinLast: Map<String, Long> = emptyMap()
    @Volatile private var hidden: Set<String> = emptySet()
    @Volatile private var builtinPins: Map<String, UInt> = emptyMap()
    @Volatile private var methods: List<CustomBrewMethod> = emptyList()

    /** How many guided brews the migration notice names, until it is dismissed. */
    @Volatile var migrationNotice: Int? = null
        private set

    /** The library couldn't be read: nothing is written over it this session. */
    @Volatile var frozen = false
        private set

    /** Whether the library on disk is this session's (false: a migration that couldn't write yet). */
    @Volatile private var committed = true

    /** The old envelope's methods couldn't be read: `brew-methods.json` isn't written this session. */
    @Volatile private var methodsFrozen = false

    /** The notice a migration that couldn't write owes once it is written. */
    @Volatile private var owedNotice: Int? = null

    /** Every write, and the load, in call order. */
    private val writes = Mutex()

    // ── Loading ──────────────────────────────────────────────────────

    /** What a load did. */
    data class LoadResult(
        /** This load migrated the old store (`recipes.json` didn't exist). */
        val migrated: Boolean,
        /** This load wrote `recipes.json`. */
        val wrote: Boolean,
        /** The library couldn't be read: frozen for the session. */
        val frozen: Boolean,
        /** Old-shape recipes this load migrated. */
        val migratedCount: Int = 0,
        /** Old ids the core's legacy cleanup dropped. */
        val droppedIds: List<String> = emptyList(),
    )

    /** Why a read of the library wrote nothing. */
    internal enum class Refusal { UNAVAILABLE, DAMAGED, CORE, UNVERIFIED, WRITE_FAILED }

    private sealed interface Read {
        class Ready(
            val library: List<JsonElement>,
            val builtinLastUsedAt: Map<String, Long>,
            val hidden: Set<String>,
            val builtinPins: Map<String, UInt>,
            val migratedCount: Int,
            val droppedIds: List<String>,
            val migrated: Boolean,
            val wrote: Boolean,
        ) : Read

        class Refused(val reason: Refusal) : Read
    }

    /** `recipe_store_load`'s answer. */
    private class Out(
        val library: List<JsonElement>,
        val writeNew: Boolean,
        val builtinLastUsedAt: Map<String, Long>,
        val migrated: Int,
        val droppedIds: List<String>,
    )

    /**
     * Read the library (§8), migrating the old store once. A damaged file is
     * kept aside and the load runs again over what is left. A file that
     * can't be read freezes the library: writing it would hide the rows that
     * couldn't be read. A migration that couldn't write keeps the library in
     * memory and writes it whole at the next change.
     */
    suspend fun load(): LoadResult = withContext(Dispatchers.IO) {
        writes.withLock { loadLocked() }
    }

    private suspend fun loadLocked(): LoadResult {
        frozen = false
        committed = true
        owedNotice = null
        val now = clock()
        var r = readLibrary(now, persist = true)
        var tries = 0
        while (r is Read.Refused && r.reason == Refusal.DAMAGED && tries++ < 3) r = readLibrary(now, persist = true)
        if (r is Read.Refused) {
            val dry = if (r.reason == Refusal.WRITE_FAILED) readLibrary(now, persist = false) else r
            if (dry !is Read.Ready) {
                log("recipe library refused (${r.reason}); frozen for this session")
                frozen = true
                lib = Lib(emptyList(), emptyList())
                Stores.recordHealth(libraryFile, WHAT, StoreHealth.UNAVAILABLE)
                loadMethods(oldReadable = false)
                loadNotice()
                return LoadResult(migrated = false, wrote = false, frozen = true)
            }
            r = dry
            committed = !dry.migrated
        }
        r as Read.Ready
        setRows(r.library)
        builtinLast = r.builtinLastUsedAt
        hidden = r.hidden
        builtinPins = r.builtinPins
        if (r.migrated && r.migratedCount > 0) {
            // The guided brews a person sees: live and their own.
            val count = liveUserCount()
            if (count > 0) {
                if (r.wrote) writeNotice(count) else owedNotice = count
            }
        }
        if (committed) Stores.recordHealth(libraryFile, WHAT, StoreHealth.OK)
        loadMethods(oldReadable = true)
        loadNotice()
        return LoadResult(r.migrated, r.wrote, frozen = false, r.migratedCount, r.droppedIds)
    }

    /** One read of the library: the web loader's `loadRecipeLibrary`. */
    private suspend fun readLibrary(now: Long, persist: Boolean): Read {
        val fresh = loadStore(libraryFile, WHAT, decode = ::decodeRows)
        var oldStore: RecipeFileStore.Old? = null
        val input: List<JsonElement>
        val request: JsonObject
        when (fresh) {
            is SafeLoad.Unavailable -> return Read.Refused(Refusal.UNAVAILABLE)
            // Kept aside: read again. Not kept aside: it stays, and blocks writes.
            is SafeLoad.Corrupt -> return Read.Refused(if (fresh.keptAt != null) Refusal.DAMAGED else Refusal.UNAVAILABLE)
            is SafeLoad.Loaded -> {
                input = fresh.value.rows
                request = storeLoadInput(newRecipes = JsonArray(input), now = now)
            }
            SafeLoad.Absent -> {
                when (val o = old.peek()) {
                    is SafeLoad.Unavailable -> return Read.Refused(Refusal.UNAVAILABLE)
                    is SafeLoad.Corrupt -> {
                        val kept = old.keepAside()
                        val stuck = kept is SafeLoad.Unavailable || (kept is SafeLoad.Corrupt && kept.keptAt == null)
                        return Read.Refused(if (stuck) Refusal.UNAVAILABLE else Refusal.DAMAGED)
                    }
                    is SafeLoad.Loaded -> oldStore = o.value
                    SafeLoad.Absent -> {}
                }
                input = oldStore?.recipes.orEmpty()
                request = storeLoadInput(
                    oldRecipes = oldStore?.let { JsonArray(it.recipes) },
                    pointers = oldStore?.pointers.orEmpty(),
                    now = now,
                )
            }
        }
        val out = storeLoad(request) ?: return Read.Refused(Refusal.CORE)
        val migrated = fresh is SafeLoad.Absent && out.writeNew
        val meta = loadStore(metaFile, META_WHAT, decode = ::decodeMeta)
        val stored = (meta as? SafeLoad.Loaded)?.value
        // A migration brings the old pointers' built-in times; any stored
        // since (a migration run again after recipes.json was set aside or
        // lost) win. The hidden built-ins are the stored ones once there are
        // any (a change made after a migration that couldn't write), else
        // the old envelope's.
        val times = if (migrated) {
            out.builtinLastUsedAt + stored?.builtinLastUsedAt.orEmpty()
        } else {
            stored?.builtinLastUsedAt.orEmpty()
        }
        val hiddenIds = stored?.hiddenBuiltins ?: oldStore?.hiddenBuiltins.orEmpty()
        val pins = stored?.builtinPins.orEmpty()
        fun ready(wrote: Boolean) = Read.Ready(out.library, times, hiddenIds, pins, out.migrated, out.droppedIds, migrated, wrote)

        if (!out.writeNew || !persist) return ready(wrote = false)
        if (!verified(input, out, now)) return Read.Refused(Refusal.UNVERIFIED)
        val prior = (fresh as? SafeLoad.Loaded)?.value?.text
        if (migrated) {
            // Before the commit point: an attempt cut off here is redone in full.
            if (!writeExact(metaFile, META_WHAT, encodeMeta(times, hiddenIds, pins))) return Read.Refused(Refusal.WRITE_FAILED)
        }
        // The commit point.
        if (!writeExact(libraryFile, WHAT, encodeRows(out.library), prior)) return Read.Refused(Refusal.WRITE_FAILED)
        return ready(wrote = true)
    }

    /**
     * Whether [out] keeps everything [input] held: every row (less the ids
     * the legacy cleanup dropped) and every id, and loading it again as the
     * new store asks for no write.
     */
    private fun verified(input: List<JsonElement>, out: Out, now: Long): Boolean {
        val dropped = out.droppedIds.toSet()
        val expected = input.filterNot { idOf(it)?.let { id -> id in dropped } == true }
        if (out.library.size != expected.size) return false
        val have = out.library.mapNotNullTo(HashSet(), ::idOf)
        if (!expected.mapNotNull(::idOf).all { it in have }) return false
        val again = storeLoad(storeLoadInput(newRecipes = JsonArray(out.library), now = now)) ?: return false
        return !again.writeNew && again.library.size == out.library.size
    }

    /**
     * Write [text] to [file] and read it back; whether it holds exactly
     * [text]. Read back wrong, the file is put back as it was ([prior]), or
     * removed when it had none, so the next load reads the old store again.
     */
    private suspend fun writeExact(file: File, what: String, text: String, prior: String? = null): Boolean {
        if (!saveStore(file, what) { text }) return false
        val back = SafeFile.peek(file) { it }
        if (back is SafeLoad.Loaded && back.recoveredFrom == null && back.value == text) return true
        log("${file.name} read back wrong; put back")
        inSaveOrder(file) {
            if (prior == null) file.delete() else runCatching { SafeFile.write(file, prior) }
        }
        return false
    }

    /**
     * The user's own brewing methods: `brew-methods.json`, or once, while it
     * doesn't exist, the old envelope's (written at once, or at the next
     * change). An old store that can't be read leaves the file unwritten.
     */
    private suspend fun loadMethods(oldReadable: Boolean) {
        methodsFrozen = false
        when (val m = loadStore(methodsFile, METHODS_WHAT, decode = ::decodeMethods)) {
            is SafeLoad.Loaded -> methods = m.value
            // Refused by SafeFile until a load reads it: nothing here can write over it.
            is SafeLoad.Unavailable -> methods = emptyList()
            is SafeLoad.Corrupt, SafeLoad.Absent -> {
                if (m is SafeLoad.Corrupt && m.keptAt == null) {
                    methods = emptyList()
                    return
                }
                val o = if (oldReadable) old.peek() else SafeLoad.Unavailable("library frozen")
                when (o) {
                    is SafeLoad.Loaded -> {
                        methods = o.value.customMethods
                        if (methods.isNotEmpty()) writeMethods()
                    }
                    SafeLoad.Absent -> methods = emptyList()
                    // Never hide the old envelope's methods behind a new file.
                    is SafeLoad.Corrupt, is SafeLoad.Unavailable -> {
                        methods = emptyList()
                        methodsFrozen = true
                    }
                }
            }
        }
    }

    private fun loadNotice() {
        migrationNotice = (loadStore(noticeFile, null, decode = ::decodeNotice) as? SafeLoad.Loaded)?.value
    }

    // ── Reads (today's screens) ──────────────────────────────────────

    /** The stored rows, tombstones and rows this build can't read included. */
    val libraryRows: List<JsonElement> get() = lib.rows

    /** Each row as today's screens read it, in stored order. */
    val views: List<LegacyRow> get() = lib.views

    /** Every row today's screens can show whole, tombstones included, in stored order. */
    val shown: List<BrewRecipe> get() = lib.views.mapNotNull { it.recipe }

    /** Live user recipes today's screens can show, favorites first, then most recent. */
    val all: List<BrewRecipe>
        get() = lib.views.filter { it.deletedAt == null }.mapNotNull { it.recipe }
            .sortedWith(compareByDescending<BrewRecipe> { it.favourite == true }.thenByDescending { it.updatedAt })

    /** The built-ins not hidden by the user. */
    val visibleBuiltins: List<BrewRecipe> get() = builtins.filter { it.id !in hidden }

    /** The hidden built-in ids. */
    val hiddenBuiltinIds: Set<String> get() = hidden

    fun isHidden(id: String): Boolean = id in hidden

    /** Built-in id → `pinRank`: the built-ins that are favorites. */
    val builtinFavorites: Map<String, UInt> get() = builtinPins

    /** Built-in id → when it was last used on this device. */
    val builtinLastUsedAt: Map<String, Long> get() = builtinLast

    /** The user's own brewing methods, tombstones included. */
    val customMethods: List<CustomBrewMethod> get() = methods

    /** Whether [id] is a built-in (catalogue membership): a hand brew, or a drink of the DE1's. */
    fun isBuiltin(id: String): Boolean = id in builtinIds || id in drinkIds

    /**
     * The built-in drinks (core `builtin_drinks`, #1488), hidden ones
     * included, in the core's order: as the core runs them, each Shot on the
     * active bag's linked profile, else the one selected on Brew. Never
     * stored, and no `BrewRecipe`: they follow [drinkProfiles].
     */
    fun drinks(): List<JsonObject> {
        val from = drinkProfiles()
        lastDrinks?.let { (key, docs) -> if (key == from) return docs }
        return readDrinks(from).also { if (it.isNotEmpty()) lastDrinks = from to it }
    }

    @Volatile private var lastDrinks: Pair<DrinkProfiles, List<JsonObject>>? = null

    private fun readDrinks(from: DrinkProfiles): List<JsonObject> = runCatching {
        CoreJson.parseToJsonElement(core("builtin_drinks", CoreJson.encodeToString(DrinkProfiles.serializer(), from))).jsonArray.map { it.jsonObject }
    }.onFailure { log("builtin_drinks failed: ${it.message}") }.getOrDefault(emptyList())

    /**
     * What the core's list views read (the web's `viewRecords`): the stored
     * rows, then each built-in in the stored shape, with its rank and last
     * use on this device.
     */
    fun viewRecords(): List<JsonElement> {
        val made = builtins.mapNotNull { docJson(it.id) }.map { CoreJson.parseToJsonElement(it).jsonObject } + drinks().map(::ranked)
        return lib.rows + made.map { d -> builtinLast[idOf(d)]?.let { at -> JsonObject(d + ("lastUsedAt" to JsonPrimitive(at))) } ?: d }
    }

    /** Built-in [doc] with the rank this device keeps for it. */
    private fun ranked(doc: JsonObject): JsonObject =
        builtinPins[idOf(doc)]?.let { JsonObject(doc + ("pinRank" to JsonPrimitive(it.toLong()))) } ?: doc

    /**
     * What a home automation hub's menu is read from: the stored rows and the
     * drinks that are favorites (no built-in hand brew needs the DE1). A
     * hidden one keeps its star but isn't offered, as with profiles. The same
     * list until one of them changes.
     */
    fun hubRecords(): List<JsonElement> {
        val rows = lib.rows
        val made = if (builtinPins.isEmpty()) emptyList() else drinks().filter { idOf(it) in builtinPins && idOf(it) !in hidden }.map(::ranked)
        if (made.isEmpty()) return rows
        lastHub?.let { if (it.rows === rows && it.made == made) return it.all }
        return (rows + made).also { lastHub = Hub(rows, made, it) }
    }

    private class Hub(val rows: List<JsonElement>, val made: List<JsonObject>, val all: List<JsonElement>)

    @Volatile private var lastHub: Hub? = null

    /** Every live recipe's id in the core's library order (§5.1): favorites, then last made, then by name. Null when it can't say. */
    fun libraryOrder(records: List<JsonElement> = viewRecords()): List<String>? = runCatching {
        val request = buildJsonObject {
            put("records", JsonArray(records))
            putJsonArray("hidden") { hidden.forEach { add(JsonPrimitive(it)) } }
            put("query", CoreJson.encodeToJsonElement(RecipeLibraryQuery.serializer(), RecipeLibraryQuery(text = "", showBuiltins = true, showHidden = true)))
        }
        CoreJson.decodeFromString(RecipeLibraryView.serializer(), core("recipe_library_view", request.toString())).ids
    }.onFailure { log("recipe_library_view failed: ${it.message}") }.getOrNull()

    /**
     * Brew's phone picker as the core ranks it (recipes-unified §5.2, the
     * web's `pickerView`): the favorites, then those made last, hand
     * brews and drinks as one list, at most three. Null when the core can't say.
     */
    fun phonePicker(records: List<JsonElement> = viewRecords()): List<String>? = runCatching {
        val request = buildJsonObject {
            put("records", JsonArray(records))
            putJsonArray("hidden") { hidden.forEach { add(JsonPrimitive(it)) } }
            put("layout", PickerLayout.Phone.string)
            put("role", PickerRole.Local.string)
        }
        CoreJson.decodeFromString(RecipePickerView.serializer(), core("recipe_picker_view", request.toString())).ids
    }.onFailure { log("recipe_picker_view failed: ${it.message}") }.getOrNull()

    /** A live user recipe today's screens can show, or a built-in, by id. */
    fun get(id: String): BrewRecipe? =
        lib.views.firstOrNull { it.id == id && it.deletedAt == null }?.recipe ?: builtins.firstOrNull { it.id == id }

    /**
     * The recipe [method] opens on: its most recently used recipe (one of the
     * user's, or a built-in), else the method's default built-in, else none
     * (espresso, drip, free text).
     */
    fun defaultFor(method: String): BrewRecipe? {
        var best: String? = null
        var bestAt = Long.MIN_VALUE
        for (v in lib.views) {
            val r = v.recipe ?: continue
            val at = v.lastUsedAt ?: continue
            if (v.deletedAt != null || r.method != method) continue
            if (best == null || at > bestAt) { best = r.id; bestAt = at }
        }
        for (b in builtins) {
            val at = builtinLast[b.id] ?: continue
            if (b.method != method) continue
            if (best == null || at > bestAt) { best = b.id; bestAt = at }
        }
        return best?.let(::get) ?: defaultBuiltinId(method)?.let(::get)
    }

    /**
     * Each used method's default, most recently used first: what today's
     * screens and the backup's `recipeMeta` call the per-method pointers.
     * Derived; nothing stored.
     */
    fun defaultsByMethod(): Map<String, String> {
        val lastAt = HashMap<String, Long>()
        for (v in lib.views) {
            val m = v.method ?: continue
            val at = v.lastUsedAt ?: continue
            if (v.deletedAt == null && at > (lastAt[m] ?: Long.MIN_VALUE)) lastAt[m] = at
        }
        for (b in builtins) {
            val at = builtinLast[b.id] ?: continue
            if (at > (lastAt[b.method] ?: Long.MIN_VALUE)) lastAt[b.method] = at
        }
        val out = LinkedHashMap<String, String>()
        for ((m, _) in lastAt.entries.sortedByDescending { it.value }) defaultFor(m)?.let { out[m] = it.id }
        return out
    }

    /**
     * A recipe as the core runs it (the unified shape, JSON), by id: the
     * stored row, or a built-in converted by the core. Null for an unknown
     * or deleted id, or a row this build can't read (it never runs, §2.9).
     */
    fun docJson(id: String): String? {
        val idx = indexOf(id)
        if (idx >= 0) {
            val v = lib.views.getOrNull(idx) ?: return null
            if (v.opaque || v.deletedAt != null) return null
            return lib.rows[idx].toString()
        }
        val builtin = builtins.firstOrNull { it.id == id } ?: return drinks().firstOrNull { idOf(it) == id }?.let(::ranked)?.toString()
        return runCatching {
            val doc = core("recipe_from_legacy", buildJsonObject { put("recipe", recipeJson(builtin)); put("nextPinRank", 0) }.toString())
            if (id in builtinPins) ranked(CoreJson.parseToJsonElement(doc).jsonObject).toString() else doc
        }.getOrNull()
    }

    // ── Changes ──────────────────────────────────────────────────────

    /**
     * Create-or-replace a USER recipe by id (bumps `updatedAt`) and persist.
     * Returns the stored recipe, or null when nothing was saved: a built-in,
     * or a row holding more than `BrewRecipe` can (never written over).
     */
    fun upsert(recipe: BrewRecipe): BrewRecipe? {
        if (isBuiltin(recipe.id)) return null
        val row = rowFor(recipe.copy(updatedAt = clock())) ?: return null
        val idx = indexOf(recipe.id)
        setRows(if (idx >= 0) lib.rows.toMutableList().also { it[idx] = row } else lib.rows + row)
        persistLibrary()
        return get(recipe.id)
    }

    /**
     * Create-or-replace a USER recipe from the editor's document (the unified
     * shape, as the core wrote it) and persist. Refused: not an object with
     * an id, a built-in's id, or a stored row this build keeps opaque or
     * can't read (never written over, §2.9).
     */
    fun putDoc(docJson: String): Boolean {
        val row = runCatching { CoreJson.parseToJsonElement(docJson) }.getOrNull() as? JsonObject ?: return false
        val id = idOf(row) ?: return false
        if (isBuiltin(id)) return false
        val idx = indexOf(id)
        if (idx >= 0 && lib.views.getOrNull(idx)?.opaque != false) return false
        setRows(if (idx >= 0) lib.rows.toMutableList().also { it[idx] = row } else lib.rows + row)
        persistLibrary()
        return true
    }

    /**
     * The stored recipes today's screens can't show as a `BrewRecipe` (a
     * machine step, a tea): live and readable, newest first. The Library
     * lists them, so the editor's recipes are never out of reach.
     */
    fun docOnly(): List<LegacyRow> =
        lib.views.filter { it.recipe == null && !it.opaque && it.deletedAt == null && it.id != null }
            .sortedByDescending { it.updatedAt ?: 0 }

    /** The live rows this build can't read: the Library lists them, and they can only be deleted. */
    fun unusable(): List<LegacyRow> =
        lib.views.filter { it.opaque && it.deletedAt == null && it.id != null }.sortedByDescending { it.updatedAt ?: 0 }

    /**
     * An editable copy of [id] (the core's `duplicate_recipe`: fresh id,
     * "<name> (copy)", credit "Adapted from …"), persisted.
     */
    fun duplicate(id: String): BrewRecipe? {
        val base = get(id) ?: return null
        val copy = runCatching { RecipeLibraryRules.duplicate(base, newId(), clock()) }.getOrNull() ?: return null
        return upsert(copy)
    }

    /** Tombstone a user recipe (an opaque row too) and persist. Built-ins can't be deleted. */
    fun remove(id: String): Boolean {
        if (isBuiltin(id)) return false
        if (!setRow(id, "deletedAt", JsonPrimitive(clock()))) return false
        persistLibrary()
        return true
    }

    /** Hide (true) or bring back (false) a built-in in the library and pickers. */
    fun setHidden(id: String, hide: Boolean): Boolean {
        if (!isBuiltin(id) || (id in hidden) == hide) return false
        hidden = if (hide) hidden + id else hidden - id
        persistMeta()
        return true
    }

    /** Whether recipe [id], a built-in or the person's own, is a favorite. */
    fun isFavorite(id: String): Boolean = if (isBuiltin(id)) id in builtinPins else id in ownFavorites

    /** The person's own recipes that are favorites. */
    val ownFavorites: Set<String> get() = lib.views.filter { it.pinRank != null && it.deletedAt == null }.mapNotNullTo(HashSet()) { it.id }

    /**
     * Add recipe [id] to the favorites, after the others, or take it out: its
     * card's star (X108). The same `pinRank` as the editor's switch; a
     * built-in's is kept beside the library, so it needs no copy.
     */
    fun setFavorite(id: String, on: Boolean): Boolean {
        if (isFavorite(id) == on) return false
        val rank = if (on) nextPinRank() else null
        if (isBuiltin(id)) {
            builtinPins = if (rank == null) builtinPins - id else builtinPins + (id to rank)
            persistMeta()
            return true
        }
        if (!setRow(id, "pinRank", rank?.let { JsonPrimitive(it.toLong()) } ?: JsonNull)) return false
        persistLibrary()
        return true
    }

    /** The rank a new favorite takes: after the last one, built-ins included (core `recipe_next_pin_rank`). */
    fun nextPinRank(): UInt = runCatching {
        core("recipe_next_pin_rank", buildJsonObject { put("records", JsonArray(viewRecords())) }.toString()).trim().toUInt()
    }.onFailure { log("recipe_next_pin_rank failed: ${it.message}") }.getOrDefault(0u)

    fun hide(id: String) = setHidden(id, true)

    fun unhide(id: String) = setHidden(id, false)

    /**
     * Remember [recipe] as just used (a run, or "Make default"), so it
     * becomes its method's default. A user recipe not stored yet is stored;
     * a built-in is remembered on this device only.
     */
    fun touch(recipe: BrewRecipe) {
        if (!isBuiltin(recipe.id) && indexOf(recipe.id) < 0 && upsert(recipe) == null) return
        touch(recipe.id)
    }

    /** Remember recipe [id] as just used, whatever its steps: a stored one, or a built-in. */
    fun touch(id: String) {
        val now = clock()
        if (isBuiltin(id)) {
            builtinLast = builtinLast + (id to now)
            persistMeta()
        } else if (setRow(id, "lastUsedAt", JsonPrimitive(now))) persistLibrary()
    }

    /** Replace the user's brewing methods and persist them. */
    fun setCustomMethods(list: List<CustomBrewMethod>) {
        methods = list
        launchWrite { writeMethods() }
    }

    /** Hide the migration notice, everywhere it shows. */
    fun dismissMigrationNotice() {
        if (migrationNotice == null) return
        migrationNotice = null
        launchWrite { inSaveOrder(noticeFile) { eraseStore(noticeFile) } }
    }

    // ── Backup and restore (§7.2) ────────────────────────────────────

    /** Every stored row with an id, verbatim: tombstones and opaque rows included, never a built-in. */
    fun backupRows(): List<JsonElement> = lib.rows.filter { idOf(it)?.let { id -> !isBuiltin(id) } == true }

    /** The ids a restore plans against: every stored row's. */
    fun ownIds(): List<String> = lib.rows.mapNotNull(::idOf)

    /**
     * A restore's rows (either shape: an old-shape row from an older backup
     * is migrated in place, verified as a load is), its methods, and when the
     * plan applies them, its defaults (as last-used times), hidden
     * built-ins and built-in favorites. Memory first, then the writes. Whether all landed.
     */
    suspend fun restore(
        rows: List<JsonElement>,
        methods: List<CustomBrewMethod>,
        defaults: Map<String, String>?,
        hiddenIds: Set<String>?,
        pins: Map<String, UInt>? = null,
    ): Boolean = writes.withLock {
        if (frozen) return@withLock false
        val now = clock()
        // Rows without an id, which no plan can name, stay.
        val list = rows + lib.rows.filter { idOf(it) == null }
        val out = storeLoad(storeLoadInput(newRecipes = JsonArray(list), now = now))
        val good = out != null && (!out.writeNew || verified(list, out, now))
        // Not verified: kept as restored, so the next load migrates it.
        setRows(if (good) out!!.library else list)
        this.methods = methods
        defaults?.let { applyDefaults(it, now) }
        hiddenIds?.let { ids -> hidden = ids.filterTo(HashSet()) { isBuiltin(it) } }
        pins?.let { ids -> builtinPins = ids.filterKeys(::isBuiltin) }
        var ok = good
        ok = writeMethods() && ok
        ok = writeMeta() && ok
        ok = writeLibrary() && ok
        ok
    }

    /** A backup's per-method pointers, as last-used times, in their order. */
    private fun applyDefaults(defaults: Map<String, String>, now: Long) {
        var rank = 0L
        for (id in defaults.values) {
            val at = now - rank++
            if (isBuiltin(id)) builtinLast = builtinLast + (id to at) else setRow(id, "lastUsedAt", JsonPrimitive(at))
        }
    }

    /** Erase all data, in memory: the files go with [erase]. */
    fun clear() {
        setRows(emptyList())
        builtinLast = emptyMap()
        hidden = emptySet()
        builtinPins = emptyMap()
        methods = emptyList()
        migrationNotice = null
        owedNotice = null
    }

    /**
     * Erase all data, on disk: every file and copy, the old store's too (or
     * the next launch would migrate the erased recipes again). After every
     * write already queued.
     */
    suspend fun erase() = writes.withLock {
        for (f in listOf(libraryFile, metaFile, methodsFile, noticeFile)) inSaveOrder(f) { eraseStore(f) }
        old.erase()
        committed = true
        frozen = false
        methodsFrozen = false
    }

    /** Wait for every write asked for so far. */
    suspend fun awaitWrites() = writes.withLock {}

    // ── Writing ──────────────────────────────────────────────────────

    /** Queue [block] after every write asked for so far (in call order, on any dispatcher). */
    private fun launchWrite(block: suspend () -> Boolean) {
        scope.launch(start = CoroutineStart.UNDISPATCHED) { writes.withLock { block() } }
    }

    private fun persistLibrary() = launchWrite { writeLibrary() }

    private fun persistMeta() = launchWrite { writeMeta() }

    /**
     * Write the library whole. After a migration that couldn't write, the
     * built-in times go first: the library is the commit point (§8), and the
     * notice it owes follows it.
     */
    private suspend fun writeLibrary(): Boolean {
        if (frozen) return false
        if (!committed && !writeMeta()) return false
        val ok = saveStore(libraryFile, WHAT) { encodeRows(lib.rows) }
        if (ok && !committed) {
            committed = true
            Stores.recordHealth(libraryFile, WHAT, StoreHealth.OK)
            owedNotice?.let { writeNotice(it) }
            owedNotice = null
        }
        return ok
    }

    /** Write the built-in times, the hidden built-ins and the favorite ones; whether they landed. */
    private suspend fun writeMeta(): Boolean {
        if (frozen) return false
        return saveStore(metaFile, META_WHAT) { encodeMeta(builtinLast, hidden, builtinPins) }
    }

    private suspend fun writeMethods(): Boolean {
        if (methodsFrozen) return false
        return saveStore(methodsFile, METHODS_WHAT) {
            CoreJson.encodeToString(ListSerializer(CustomBrewMethod.serializer()), methods)
        }
    }

    /** Write the notice once the migration is on disk; it shows from now. */
    private suspend fun writeNotice(count: Int) {
        if (loadStore(noticeFile, null, decode = ::decodeNotice) is SafeLoad.Unavailable) return
        if (saveStore(noticeFile, NOTICE_WHAT) { buildJsonObject { put("count", count) }.toString() }) {
            migrationNotice = count
        }
    }

    // ── Rows ─────────────────────────────────────────────────────────

    private fun setRows(rows: List<JsonElement>) {
        val views = if (rows.isEmpty()) {
            emptyList()
        } else {
            runCatching {
                val out = core("recipe_legacy_views", buildJsonObject { put("rows", JsonArray(rows)) }.toString())
                CoreJson.decodeFromString(ListSerializer(LegacyRow.serializer()), out)
            }.getOrElse {
                log("recipe_legacy_views failed: ${it.message}")
                emptyList()
            }
        }
        // A view per row, or none: a row is never shown as another.
        lib = Lib(rows, if (views.size == rows.size) views else emptyList())
    }

    /** The index of the row with [id], read from the row itself. */
    private fun indexOf(id: String): Int = lib.rows.indexOfFirst { idOf(it) == id }

    private fun liveUserCount(): Int =
        lib.rows.count { row -> idOf(row)?.let { !isBuiltin(it) } == true && (row as? JsonObject)?.get("deletedAt").let { it == null || it is JsonNull } }

    /** The stored row for [recipe] (core `recipe_from_legacy`), or null when refused. */
    private fun rowFor(recipe: BrewRecipe): JsonElement? {
        val idx = indexOf(recipe.id)
        val input = buildJsonObject {
            put("recipe", recipeJson(recipe))
            if (idx >= 0) put("base", lib.rows[idx])
            put("nextPinRank", if (recipe.favourite == true) nextPinRank().toLong() else 0)
        }
        return runCatching { CoreJson.parseToJsonElement(core("recipe_from_legacy", input.toString())) }
            .onFailure { log("recipe ${recipe.id} not saved: ${it.message}") }
            .getOrNull()
    }

    /** Set `lastUsedAt`, `deletedAt` or `pinRank` (null: none) on the row [id] (core `recipe_row_set`). */
    private fun setRow(id: String, field: String, value: JsonPrimitive): Boolean {
        val idx = indexOf(id)
        if (idx < 0) return false
        val input = buildJsonObject {
            put("row", lib.rows[idx])
            put(field, value)
        }
        val row = runCatching { CoreJson.parseToJsonElement(core("recipe_row_set", input.toString())) }.getOrNull() ?: return false
        setRows(lib.rows.toMutableList().also { it[idx] = row })
        return true
    }

    private fun recipeJson(recipe: BrewRecipe): JsonElement = CoreJson.encodeToJsonElement(BrewRecipe.serializer(), recipe)

    private fun storeLoad(input: JsonObject): Out? = runCatching {
        val o = CoreJson.parseToJsonElement(core("recipe_store_load", input.toString())).jsonObject
        val notes = o["notes"]?.jsonObject
        Out(
            library = o["library"]!!.jsonArray.toList(),
            writeNew = o["writeNew"]!!.jsonPrimitive.content == "true",
            builtinLastUsedAt = o["builtinLastUsedAt"]?.jsonObject.orEmpty()
                .mapNotNull { (id, t) -> t.jsonPrimitive.longOrNull?.let { id to it } }.toMap(),
            migrated = notes?.get("migrated")?.jsonPrimitive?.intOrNull ?: 0,
            droppedIds = notes?.get("droppedIds")?.jsonArray.orEmpty().map { it.jsonPrimitive.content },
        )
    }.onFailure { log("recipe_store_load failed: ${it.message}") }.getOrNull()

    private fun log(line: String) = DiagLog.add("recipes: $line")

    /** A stored library file: its rows and its text as read. */
    private class Rows(val rows: List<JsonElement>, val text: String)

    /** A stored meta file. */
    private class Meta(val builtinLastUsedAt: Map<String, Long>, val hiddenBuiltins: Set<String>, val builtinPins: Map<String, UInt>)

    companion object {
        /** The unified library (spec §8's `filesDir/recipes.json`). */
        const val LIBRARY_FILE = "recipes.json"
        /** `builtinLastUsedAt`, the hidden built-ins and the favorite ones. */
        const val META_FILE = "recipe-meta.json"
        /** The user's own brewing methods. */
        const val METHODS_FILE = "brew-methods.json"
        /** The migration notice still to show. */
        const val NOTICE_FILE = "recipe-notice.json"

        /** Every file the store writes (Erase all data, the startup checks). */
        val FILES = listOf(LIBRARY_FILE, META_FILE, METHODS_FILE, NOTICE_FILE)

        const val WHAT = "recipes"
        const val META_WHAT = "recipe defaults"
        const val METHODS_WHAT = "brewing methods"
        private const val NOTICE_WHAT = "recipe notice"

        private fun idOf(row: JsonElement): String? =
            ((row as? JsonObject)?.get("id") as? JsonPrimitive)?.takeIf { it.isString }?.content

        private fun storeLoadInput(
            newRecipes: JsonArray? = null,
            oldRecipes: JsonArray? = null,
            pointers: Map<String, String> = emptyMap(),
            now: Long,
        ): JsonObject = buildJsonObject {
            put("newRecipes", newRecipes ?: JsonNull)
            put("oldRecipes", oldRecipes ?: JsonNull)
            put("pointers", JsonObject(pointers.mapValues { JsonPrimitive(it.value) }))
            put("now", now)
        }

        private fun decodeRows(text: String): Rows {
            val list = CoreJson.parseToJsonElement(text) as? JsonArray
                ?: throw IllegalArgumentException("recipes: not a list")
            return Rows(list.toList(), text)
        }

        private fun decodeMeta(text: String): Meta {
            val o = CoreJson.parseToJsonElement(text) as? JsonObject
                ?: throw IllegalArgumentException("recipe defaults: not an object")
            val times = (o["builtinLastUsedAt"] as? JsonObject).orEmpty()
                .mapNotNull { (id, t) -> (t as? JsonPrimitive)?.longOrNull?.let { id to it } }.toMap()
            val hidden = (o["hiddenBuiltins"] as? JsonArray).orEmpty()
                .mapNotNull { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content }.toSet()
            val pins = (o["builtinPins"] as? JsonObject).orEmpty()
                .mapNotNull { (id, r) -> (r as? JsonPrimitive)?.content?.toUIntOrNull()?.let { id to it } }.toMap()
            return Meta(times, hidden, pins)
        }

        private fun encodeMeta(times: Map<String, Long>, hidden: Set<String>, pins: Map<String, UInt>): String = buildJsonObject {
            put("builtinLastUsedAt", JsonObject(times.toSortedMap().mapValues { JsonPrimitive(it.value) }))
            put("hiddenBuiltins", JsonArray(hidden.sorted().map(::JsonPrimitive)))
            if (pins.isNotEmpty()) put("builtinPins", JsonObject(pins.toSortedMap().mapValues { JsonPrimitive(it.value.toLong()) }))
        }.toString()

        private fun encodeRows(rows: List<JsonElement>): String = JsonArray(rows).toString()

        private fun decodeMethods(text: String): List<CustomBrewMethod> =
            CoreJson.decodeFromString(ListSerializer(CustomBrewMethod.serializer()), text)

        private fun decodeNotice(text: String): Int {
            val count = (CoreJson.parseToJsonElement(text) as? JsonObject)?.get("count")?.jsonPrimitive?.intOrNull
            require(count != null && count > 0) { "recipe notice: no count" }
            return count
        }
    }
}
