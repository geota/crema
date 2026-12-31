package coffee.crema.brew

import coffee.crema.brew.RecipeLibraryStore.Companion.LIBRARY_FILE
import coffee.crema.brew.RecipeLibraryStore.Companion.META_FILE
import coffee.crema.brew.RecipeLibraryStore.Companion.METHODS_FILE
import coffee.crema.brew.RecipeLibraryStore.Companion.NOTICE_FILE
import coffee.crema.core.BrewRecipe
import coffee.crema.core.BrewStep
import coffee.crema.core.BrewStepKind
import coffee.crema.core.CustomBrewMethod
import coffee.crema.core.StepAdvance
import coffee.crema.core.recipeCall
import coffee.crema.persist.KeptAsideNotices
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.Stores
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * [RecipeLibraryStore], the unified recipe library on Android (recipes-unified
 * §8, R12): the migration of the old store, what a damaged, unreadable or
 * unwritable file does, the verification before anything is written, the rows
 * today's screens can't show, tombstones, restore and the migration notice.
 * Through the real store code, real files and the real core over its FFI.
 */
class RecipeLibraryStoreTest {
    @get:Rule val tmp = TemporaryFolder()

    private val fixture = File("../../core/de1-domain/tests/fixtures/recipes/android-brew-recipes.json")
    private var now = NOW
    private val clock: () -> Long = { now++ }

    @Before fun reset() {
        SafeFile.resetForTest()
        Stores.resetForTest()
        SaveFloor.resetForTest()
        KeptAsideNotices.drain()
    }

    @After fun cleanup() {
        SafeFile.resetForTest()
        Stores.resetForTest()
        SaveFloor.resetForTest()
    }

    private fun file(name: String) = File(tmp.root, name)

    private fun rows(): List<JsonObject> = Json.parseToJsonElement(file(LIBRARY_FILE).readText()).jsonArray.map { it.jsonObject }

    private fun row(id: String): JsonObject = rows().single { it["id"]?.jsonPrimitive?.content == id }

    private fun meta(): JsonObject = Json.parseToJsonElement(file(META_FILE).readText()).jsonObject

    private fun ids(list: List<JsonElement>) = list.map { it.jsonObject["id"]!!.jsonPrimitive.content }

    /** The Android fixture store (what `RecipeFileStore` wrote), with a custom method in its envelope. */
    private fun seedOld(): ByteArray {
        val env = Json.parseToJsonElement(fixture.readText()).jsonObject
        val text = JsonObject(env + ("customMethods" to Json.parseToJsonElement(METHODS))).toString()
        file(OLD).writeText(text)
        return file(OLD).readBytes()
    }

    /** A store over the temp dir, its queued writes awaited before it returns. */
    private fun <T> withStore(
        core: (String, String) -> String = ::recipeCall,
        block: suspend CoroutineScope.(RecipeLibraryStore) -> T,
    ): T = runBlocking {
        val store = RecipeLibraryStore(tmp.root, this, core = core, clock = clock)
        block(store).also { store.awaitWrites() }
    }

    private fun sample(id: String, method: String = "pourover") = BrewRecipe(
        id = id, name = "Sample brew", method = method, doseG = 15f, waterG = 250f, tempC = 94f,
        steps = listOf(BrewStep(kind = BrewStepKind.Pour, targetWaterG = 250f, durationS = 60, advance = StepAdvance.Auto)),
        favourite = false, createdAt = 1, updatedAt = 2,
    )

    // ── The migration ────────────────────────────────────────────────

    @Test
    fun `migrates the old store, keeping every recipe, its defaults, hidden built-ins and custom methods`() {
        val oldBytes = seedOld()
        val loaded = withStore { s ->
            s.load().also {
                assertEquals(setOf(A1, A2, A3, A4), s.views.mapNotNull { it.id }.toSet())
                // The aeropress pointer is a last-used time on its recipe; the
                // pourover pointer at a built-in is a built-in time.
                assertEquals(A1, s.defaultFor("aeropress")?.id)
                assertEquals(V60_1_CUP, s.defaultFor("pourover")?.id)
                assertNotNull(s.builtinLastUsedAt[V60_1_CUP])
                assertEquals(setOf(MOKA), s.hiddenBuiltinIds)
                assertEquals(listOf("custom:0193a1b2-0000-7000-8000-0000000000c1"), s.customMethods.map { it.id })
                // Today's screens see the live ones; the tombstone stays stored.
                assertEquals(setOf(A1, A2, A3), s.all.map { it.id }.toSet())
                assertEquals(4, s.shown.size)
                assertEquals(3, s.migrationNotice)
                assertEquals(mapOf("pourover" to V60_1_CUP, "aeropress" to A1), s.defaultsByMethod())
            }
        }
        assertTrue(loaded.migrated && loaded.wrote && !loaded.frozen)
        assertEquals(4, loaded.migratedCount)
        // Written: the library, the built-in time, the methods and the notice.
        assertEquals(listOf(A1, A2, A3, A4), ids(rows()))
        assertTrue(rows().all { it["v"] != null }, "every row is the new shape")
        assertNotNull(row(A1)["lastUsedAt"])
        assertNotNull(row(A4)["deletedAt"])
        assertEquals(setOf(V60_1_CUP), meta()["builtinLastUsedAt"]!!.jsonObject.keys)
        assertEquals(listOf(MOKA), meta()["hiddenBuiltins"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertEquals(Json.parseToJsonElement(METHODS), Json.parseToJsonElement(file(METHODS_FILE).readText()))
        assertEquals(3, Json.parseToJsonElement(file(NOTICE_FILE).readText()).jsonObject["count"]!!.jsonPrimitive.long.toInt())
        // The old store is never written or removed.
        assertContentEquals(oldBytes, file(OLD).readBytes())
    }

    @Test
    fun `a second load writes nothing and reads the same library, and a dismissed notice stays dismissed`() {
        seedOld()
        val first = withStore { s -> s.load(); s.dismissMigrationNotice(); s.views }
        assertFalse(file(NOTICE_FILE).exists())
        val written = listOf(LIBRARY_FILE, META_FILE, METHODS_FILE).associateWith { file(it).readText() }
        val again = withStore { s ->
            val r = s.load()
            assertNull(s.migrationNotice)
            assertEquals(first, s.views)
            assertEquals(A1, s.defaultFor("aeropress")?.id)
            r
        }
        assertFalse(again.migrated || again.wrote || again.frozen)
        assertEquals(written, listOf(LIBRARY_FILE, META_FILE, METHODS_FILE).associateWith { file(it).readText() })
        assertFalse(file(NOTICE_FILE).exists(), "the notice is written once")
    }

    @Test
    fun `custom methods missing beside a migrated library are read from the old store again`() {
        seedOld()
        withStore { s -> s.load() }
        file(METHODS_FILE).delete()
        withStore { s ->
            s.load()
            assertEquals(1, s.customMethods.size)
        }
        assertTrue(file(METHODS_FILE).exists())
    }

    @Test
    fun `a custom method change is written to its own file, never to the old store`() {
        val oldBytes = seedOld()
        withStore { s ->
            s.load()
            s.setCustomMethods(s.customMethods + METHOD_2)
        }
        assertEquals(2, Json.parseToJsonElement(file(METHODS_FILE).readText()).jsonArray.size)
        assertContentEquals(oldBytes, file(OLD).readBytes())
        withStore { s -> s.load(); assertEquals(2, s.customMethods.size) }
    }

    // ── Damaged, unreadable and unwritable files ─────────────────────

    @Test
    fun `a damaged library is kept aside and the old store is migrated again`() {
        seedOld()
        file(LIBRARY_FILE).writeText("""[{"id":"cut-off""")
        val r = withStore { s -> s.load().also { assertEquals(3, s.all.size) } }
        assertTrue(r.migrated && r.wrote)
        assertEquals(4, rows().size)
        val kept = SafeFile.keptAside(file(LIBRARY_FILE))
        assertEquals("""[{"id":"cut-off""", kept.single().readText())
    }

    @Test
    fun `a damaged old store is kept aside and nothing is migrated from it`() {
        file(OLD).writeText("""{"recipes":[{"id":"cut""")
        val r = withStore { s -> s.load().also { assertTrue(s.all.isEmpty()) } }
        assertFalse(r.migrated || r.wrote || r.frozen)
        assertFalse(file(LIBRARY_FILE).exists())
        assertFalse(file(META_FILE).exists())
        assertEquals("""{"recipes":[{"id":"cut""", SafeFile.keptAside(file(OLD)).single().readText())
    }

    @Test
    fun `an unreadable library freezes the store for the session`() {
        seedOld()
        file(LIBRARY_FILE).mkdirs() // reading a directory fails: not a decode failure
        val r = withStore { s ->
            s.load().also {
                s.upsert(sample("recipe:new"))
                s.hide(MOKA)
                s.touch(s.builtins.first())
            }
        }
        assertTrue(r.frozen)
        assertTrue(file(LIBRARY_FILE).isDirectory, "never written over")
        assertFalse(file(META_FILE).exists(), "no built-in times written over a library that wasn't read")
    }

    @Test
    fun `an unreadable old store is never hidden behind a new library, built-in times or methods`() {
        val oldDir = file(OLD).apply { mkdirs() }
        val r = withStore { s ->
            s.load().also {
                s.upsert(sample("recipe:new"))
                s.touch(s.builtins.first())
                s.setCustomMethods(listOf(METHOD_2))
            }
        }
        assertTrue(r.frozen)
        assertTrue(oldDir.isDirectory)
        assertFalse(file(LIBRARY_FILE).exists())
        assertFalse(file(META_FILE).exists())
        assertFalse(file(METHODS_FILE).exists())
    }

    @Test
    fun `a migration that cannot write keeps the library in memory and writes it whole at the next change, built-in times first`() {
        seedOld()
        SafeFile.beforeRename = { if (it.name.startsWith(LIBRARY_FILE)) throw IOException("disk full") }
        withStore { s ->
            val r = s.load()
            assertTrue(r.migrated && !r.wrote && !r.frozen)
            assertEquals(3, s.all.size, "in memory")
            assertNull(s.migrationNotice, "no notice before the migration is written")
        }
        assertFalse(file(LIBRARY_FILE).exists())
        assertFalse(file(NOTICE_FILE).exists())
        // Next session, the built-in times can't be written: neither is the library.
        file(META_FILE).delete()
        SafeFile.resetForTest()
        SafeFile.beforeRename = { if (it.name.startsWith(META_FILE)) throw IOException("disk full") }
        withStore { s ->
            s.load()
            s.remove(A3)
        }
        assertFalse(file(LIBRARY_FILE).exists(), "the library waits for the built-in times")
        // Then they can: the whole library lands, after them, and the notice with it.
        SafeFile.resetForTest()
        file(META_FILE).delete()
        SafeFile.beforeRename = { if (it.name.startsWith(LIBRARY_FILE)) throw IOException("disk full") }
        withStore { s ->
            assertFalse(s.load().wrote)
            SafeFile.beforeRename = {}
            s.remove(A3)
            s.awaitWrites()
            assertEquals(3, s.migrationNotice)
        }
        assertEquals(listOf(A1, A2, A3, A4), ids(rows()))
        assertNotNull(row(A3)["deletedAt"])
        assertNotNull(meta()["builtinLastUsedAt"]!!.jsonObject[V60_1_CUP])
        assertTrue(file(NOTICE_FILE).exists())
        val again = withStore { s -> s.load() }
        assertFalse(again.migrated || again.wrote)
    }

    // ── Verified before it is written ────────────────────────────────

    /** The real core, with [rewrite] applied to `recipe_store_load`'s answer when [whenInput] holds. */
    private fun misbehaving(whenInput: (JsonObject) -> Boolean, rewrite: (JsonObject) -> JsonObject): (String, String) -> String = { fn, input ->
        val out = recipeCall(fn, input)
        if (fn == "recipe_store_load" && whenInput(Json.parseToJsonElement(input).jsonObject)) {
            rewrite(Json.parseToJsonElement(out).jsonObject).toString()
        } else {
            out
        }
    }

    private val migrating: (JsonObject) -> Boolean = { it["oldRecipes"] !is JsonNull }
    private val reloading: (JsonObject) -> Boolean = { it["newRecipes"] !is JsonNull }

    private fun assertRefused(core: (String, String) -> String) {
        val oldBytes = seedOld()
        val r = withStore(core) { s -> s.load().also { assertTrue(s.all.isEmpty()) } }
        assertTrue(r.frozen)
        assertFalse(file(LIBRARY_FILE).exists())
        assertFalse(file(META_FILE).exists())
        assertFalse(file(NOTICE_FILE).exists())
        assertContentEquals(oldBytes, file(OLD).readBytes())
    }

    @Test
    fun `nothing is written when the library to write would lose a row`() = assertRefused(
        misbehaving(migrating) { o -> JsonObject(o + ("library" to JsonArray(o["library"]!!.jsonArray.drop(1)))) },
    )

    @Test
    fun `nothing is written when the library to write would lose an id`() = assertRefused(
        misbehaving(migrating) { o ->
            val lib = o["library"]!!.jsonArray.mapIndexed { i, r ->
                if (i == 0) JsonObject(r.jsonObject + ("id" to JsonPrimitive("recipe:other"))) else r
            }
            JsonObject(o + ("library" to JsonArray(lib)))
        },
    )

    @Test
    fun `nothing is written when loading the library again would still ask for a write`() = assertRefused(
        misbehaving(reloading) { o -> JsonObject(o + ("writeNew" to JsonPrimitive(true))) },
    )

    @Test
    fun `nothing is written when the library to write would lose a row with no id`() {
        val env = Json.parseToJsonElement(fixture.readText()).jsonObject
        val noId = JsonObject(Json.parseToJsonElement(OLD_SHAPE).jsonObject - "id")
        val recipes = JsonArray(env["recipes"]!!.jsonArray + noId)
        file(OLD).writeText(JsonObject(env + ("recipes" to recipes)).toString())
        val oldBytes = file(OLD).readBytes()
        val r = withStore(
            misbehaving(migrating) { o ->
                JsonObject(o + ("library" to JsonArray(o["library"]!!.jsonArray.filter { it.jsonObject["id"] != null })))
            },
        ) { s -> s.load() }
        assertTrue(r.frozen)
        assertFalse(file(LIBRARY_FILE).exists())
        assertContentEquals(oldBytes, file(OLD).readBytes())
    }

    @Test
    fun `a library that reads back wrong is put back, and the old store is read again next time`() {
        val oldBytes = seedOld()
        SafeFile.beforeRename = { if (it.name.startsWith(LIBRARY_FILE)) it.writeText("[]") }
        withStore { s ->
            val r = s.load()
            assertTrue(r.migrated && !r.wrote, "a write that read back wrong isn't a write")
            assertEquals(3, s.all.size, "in memory")
        }
        assertFalse(file(LIBRARY_FILE).exists(), "put back as it was: absent")
        SafeFile.resetForTest()
        val again = withStore { s -> s.load().also { assertEquals(3, s.all.size) } }
        assertTrue(again.migrated && again.wrote)
        assertContentEquals(oldBytes, file(OLD).readBytes())
    }

    @Test
    fun `a library that needs a rewrite keeps its built-in times and hidden built-ins`() {
        // recipes.json with an old-shape row (as a restore can leave it), and
        // the built-in times and hidden built-ins a person set.
        file(LIBRARY_FILE).writeText("[$OLD_SHAPE]")
        file(META_FILE).writeText("""{"builtinLastUsedAt":{"$V60_1_CUP":1790000009000},"hiddenBuiltins":["$MOKA"]}""")
        withStore { s ->
            val r = s.load()
            assertTrue(r.wrote && !r.migrated, "the row is rewritten in place, not migrated")
            assertEquals(1790000009000, s.builtinLastUsedAt[V60_1_CUP])
            assertTrue(s.isHidden(MOKA))
        }
        assertEquals(1790000009000, meta()["builtinLastUsedAt"]!!.jsonObject[V60_1_CUP]!!.jsonPrimitive.long)
        assertNotNull(row("recipe:restored")["v"])
    }

    @Test
    fun `a migration run again keeps the hidden built-ins changed since, over the old store's`() {
        seedOld()
        // A migration whose library couldn't be written, then Moka shown again.
        file(META_FILE).writeText("""{"builtinLastUsedAt":{},"hiddenBuiltins":[]}""")
        withStore { s ->
            assertTrue(s.load().migrated)
            assertFalse(s.isHidden(MOKA), "the stored choice, not the old store's")
        }
    }

    @Test
    fun `a migration run again after the library was set aside keeps the built-in times stored since`() {
        seedOld()
        // recipes.json set aside (or lost with its backups) long after the
        // first migration: recipe-meta.json holds the times used since.
        file(META_FILE).writeText(
            """{"builtinLastUsedAt":{"$V60_1_CUP":1790000009000,"builtin:aeropress-official":1790000008000},"hiddenBuiltins":[]}""",
        )
        withStore { s ->
            assertTrue(s.load().migrated)
            assertEquals(1790000009000, s.builtinLastUsedAt[V60_1_CUP], "the stored time, not the old pointer's")
            assertEquals(1790000008000, s.builtinLastUsedAt["builtin:aeropress-official"])
        }
        val times = meta()["builtinLastUsedAt"]!!.jsonObject
        assertEquals(1790000009000, times[V60_1_CUP]!!.jsonPrimitive.long)
        assertEquals(1790000008000, times["builtin:aeropress-official"]!!.jsonPrimitive.long)
    }

    // ── Rows today's screens can't show ──────────────────────────────

    @Test
    fun `a row from a newer Crema is kept through every edit, never offered, and written back unchanged`() {
        file(LIBRARY_FILE).writeText("[$FUTURE]")
        withStore { s ->
            assertFalse(s.load().wrote)
            assertNull(s.get(FUTURE_ID))
            assertTrue(s.all.isEmpty() && s.shown.isEmpty())
            assertNull(s.docJson(FUTURE_ID), "it never runs")
            assertNotNull(s.upsert(sample("recipe:a")))
            s.touch(s.get("recipe:a")!!)
            s.remove("recipe:a")
        }
        assertEquals(Json.parseToJsonElement(FUTURE), row(FUTURE_ID))
        // It can be deleted, as a tombstone, and nothing else changes.
        withStore { s -> s.load(); assertTrue(s.remove(FUTURE_ID)) }
        val gone = row(FUTURE_ID)
        assertNotNull(gone["deletedAt"])
        assertEquals(Json.parseToJsonElement(FUTURE), JsonObject(gone - "deletedAt"))
    }

    @Test
    fun `a recipe holding more than BrewRecipe can is never written over by today's editor`() {
        seedOld()
        withStore { s -> s.load() }
        val rich = JsonObject(row(A1) + ("drinker" to JsonPrimitive("Sample Person")))
        file(LIBRARY_FILE).writeText(JsonArray(rows().map { if (it["id"]!!.jsonPrimitive.content == A1) rich else it }).toString())
        val before = file(LIBRARY_FILE).readText()
        withStore { s ->
            s.load()
            assertNull(s.get(A1), "not offered to the editor")
            assertNotNull(s.docJson(A1), "the runner still reads it")
            assertNull(s.upsert(sample(A1, "aeropress")), "refused")
        }
        assertEquals(before, file(LIBRARY_FILE).readText())
    }

    // ── Tombstones, defaults, the runner's JSON ──────────────────────

    @Test
    fun `a deleted default falls back to the next most recent, and stays stored as a tombstone`() {
        seedOld()
        withStore { s ->
            s.load()
            val mine = s.upsert(sample("recipe:mine", "aeropress"))!!
            s.touch(mine)
            assertEquals("recipe:mine", s.defaultFor("aeropress")?.id)
            s.remove("recipe:mine")
            assertEquals(A1, s.defaultFor("aeropress")?.id)
            s.remove(A1)
            // No used recipe left: the method's default built-in.
            assertEquals("builtin:aeropress-official", s.defaultFor("aeropress")?.id)
            assertNull(s.docJson(A1), "a deleted recipe never runs")
            assertTrue(ids(s.backupRows()).containsAll(listOf("recipe:mine", A1)))
        }
        assertNotNull(row("recipe:mine")["deletedAt"])
    }

    @Test
    fun `the runner reads a stored row as stored and a built-in in the new shape`() {
        seedOld()
        withStore { s ->
            s.load()
            assertEquals(row(A2), Json.parseToJsonElement(s.docJson(A2)!!))
            val builtin = Json.parseToJsonElement(s.docJson(V60_1_CUP)!!).jsonObject
            assertEquals(V60_1_CUP, builtin["id"]!!.jsonPrimitive.content)
            assertNotNull(builtin["v"])
            assertNull(s.docJson("recipe:unknown"))
        }
    }

    // ── The star on a card (X108) ────────────────────────────────────

    @Test
    fun `built-ins and own recipes are favorites in one order, each new one last, across a restart`() {
        val own = "recipe:own"
        fun rank(s: RecipeLibraryStore, id: String) = Json.parseToJsonElement(s.docJson(id)!!).jsonObject["pinRank"]?.takeIf { it !is JsonNull }?.jsonPrimitive?.long
        withStore { s ->
            s.load()
            s.upsert(sample(own))
            val updated = s.get(own)!!.updatedAt
            for (id in listOf(V60_1_CUP, own, AMERICANO)) assertTrue(s.setFavorite(id, true))
            assertFalse(s.setFavorite(own, true), "it already is one")
            assertEquals(listOf<Long?>(0, 1, 2), listOf(V60_1_CUP, own, AMERICANO).map { rank(s, it) })
            assertEquals(updated, s.get(own)!!.updatedAt, "a star isn't an edit")
            assertEquals(3u, s.nextPinRank())
        }
        assertEquals(listOf(own), ids(rows()), "a built-in is never stored")
        withStore { s ->
            s.load()
            assertEquals(listOf(V60_1_CUP, own, AMERICANO), s.libraryOrder()?.take(3))
            assertEquals(listOf(V60_1_CUP, own, AMERICANO), s.phonePicker())
            // The hub's menu: the ones that need the DE1, the same list until something changes.
            assertEquals(listOf(AMERICANO), coffee.crema.ui.hubRecipeMenu(s.hubRecords()).map { it.id })
            assertTrue(s.hubRecords() === s.hubRecords())
            s.hide(AMERICANO)
            assertTrue(coffee.crema.ui.hubRecipeMenu(s.hubRecords()).isEmpty(), "hidden: not offered")
            assertTrue(s.isFavorite(AMERICANO), "but it keeps its star")
            assertTrue(s.setFavorite(V60_1_CUP, false) && s.setFavorite(own, false))
        }
        withStore { s ->
            s.load()
            assertEquals(listOf(false, false, true), listOf(V60_1_CUP, own, AMERICANO).map(s::isFavorite))
        }
    }

    @Test
    fun `a copy of a favorite built-in is not one`() = withStore { s ->
        s.load()
        s.setFavorite(V60_1_CUP, true)
        val copy = assertNotNull(s.duplicate(V60_1_CUP))
        assertFalse(s.isFavorite(copy.id))
        assertTrue(s.isFavorite(V60_1_CUP))
    }

    // ── Restore (§7.2) ───────────────────────────────────────────────

    @Test
    fun `a restore migrates old-shape rows in place and its pointers become last-used times`() {
        val restored = withStore { s ->
            s.load()
            s.restore(
                rows = listOf(Json.parseToJsonElement(OLD_SHAPE), Json.parseToJsonElement(FUTURE)),
                methods = listOf(METHOD_2),
                defaults = linkedMapOf("pourover" to "recipe:restored", "aeropress" to "builtin:aeropress-official"),
                hiddenIds = setOf(MOKA, "recipe:not-a-builtin"),
            ).also {
                assertEquals("recipe:restored", s.defaultFor("pourover")?.id)
                assertEquals("builtin:aeropress-official", s.defaultFor("aeropress")?.id)
            }
        }
        assertTrue(restored)
        assertNotNull(row("recipe:restored")["v"], "migrated")
        assertNotNull(row("recipe:restored")["lastUsedAt"])
        assertEquals(Json.parseToJsonElement(FUTURE), row(FUTURE_ID))
        assertNotNull(meta()["builtinLastUsedAt"]!!.jsonObject["builtin:aeropress-official"])
        assertEquals(listOf(MOKA), meta()["hiddenBuiltins"]!!.jsonArray.map { it.jsonPrimitive.content })
        assertEquals(listOf("custom:0193a1b2-0000-7000-8000-0000000000c2"), Json.parseToJsonElement(file(METHODS_FILE).readText()).jsonArray.map { it.jsonObject["id"]!!.jsonPrimitive.content })
        val again = withStore { s -> s.load().also { assertEquals("recipe:restored", s.defaultFor("pourover")?.id) } }
        assertFalse(again.wrote, "what a restore writes loads with no further write")
    }

    @Test
    fun `erase removes every file, the old store's too`() {
        seedOld()
        withStore { s ->
            s.load()
            s.clear()
            s.erase()
            assertTrue(s.all.isEmpty())
        }
        for (f in RecipeLibraryStore.FILES + OLD) assertFalse(file(f).exists(), f)
    }

    private companion object {
        const val NOW = 1_800_000_000_000
        const val AMERICANO = "builtin:drink-americano"
        const val OLD = "brew-recipes.json"
        const val A1 = "recipe:0193a1b2-0000-7000-8000-00000000a001"
        const val A2 = "recipe:0193a1b2-0000-7000-8000-00000000a002"
        const val A3 = "recipe:0193a1b2-0000-7000-8000-00000000a003"
        const val A4 = "recipe:0193a1b2-0000-7000-8000-00000000a004"
        const val V60_1_CUP = "builtin:hoffmann-1-cup-v60"
        const val MOKA = "builtin:hoffmann-moka"
        const val METHODS = """[{"id":"custom:0193a1b2-0000-7000-8000-0000000000c1","label":"Sample method","style":"percolation","createdAt":1,"updatedAt":2}]"""
        val METHOD_2 = CustomBrewMethod(id = "custom:0193a1b2-0000-7000-8000-0000000000c2", label = "Other sample", createdAt = 3, updatedAt = 4)
        const val FUTURE_ID = "recipe:future"
        /** A row from a newer Crema: this build keeps it opaque. */
        const val FUTURE = """{"v":99,"id":"recipe:future","name":"From a newer Crema","parts":[1,2],"updatedAt":5}"""
        /** A backup line from before the unified library, as a restore hands it over. */
        const val OLD_SHAPE = """{"id":"recipe:restored","name":"Restored brew","method":"pourover","doseG":15.0,"waterG":250.0,""" +
            """"steps":[{"kind":"pour","targetWaterG":250.0,"advance":"auto"}],"favourite":false,"createdAt":1,"updatedAt":2}"""
    }
}
