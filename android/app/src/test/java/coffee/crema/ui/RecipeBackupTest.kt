package coffee.crema.ui

import coffee.crema.brew.RecipeFileStore
import coffee.crema.brew.RecipeLibraryStore
import coffee.crema.history.wholeFrom
import coffee.crema.maintenance.defaultMaintenanceState
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.Stores
import coffee.crema.settings.AppPrefs
import coffee.crema.visualizer.DEFAULT_VISUALIZER_SYNC_PREFS
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * Backups of the unified recipe library (recipes-unified §7.2, R12): every
 * stored row rides verbatim (rows this build keeps opaque and tombstones
 * included) with the `recipeMeta` line, and a restore of that backup on
 * another device gives the same library back. Through the real export, the
 * core's import plan and the real store.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [35])
class RecipeBackupTest {
    @get:Rule val tmp = TemporaryFolder()

    private val json = coreJson
    private val now = 1_800_000_000_000
    private val fixture = File("../../core/de1-domain/tests/fixtures/recipes/android-brew-recipes.json")

    @Before fun reset() {
        SafeFile.resetForTest()
        Stores.resetForTest()
        SaveFloor.resetForTest()
    }

    @After fun cleanup() = reset()

    private fun <T> withStore(dir: File, block: suspend CoroutineScope.(RecipeLibraryStore) -> T): T = runBlocking {
        val store = RecipeLibraryStore(dir, this)
        block(store).also { store.awaitWrites() }
    }

    private fun snapshot(store: RecipeLibraryStore) = BackupSnapshot(
        customs = emptyList(),
        full = wholeFrom(emptyList()),
        state = MainUiState(
            maintenance = defaultMaintenanceState(now),
            brewLibrary = BrewLibraryUi(
                lastRecipeByMethod = store.defaultsByMethod(),
                hiddenBuiltinRecipes = store.hiddenBuiltinIds,
                builtinPins = store.builtinFavorites,
                customMethods = store.customMethods,
            ),
        ),
        pinned = emptySet(),
        hidden = emptySet(),
        prefs = AppPrefs(),
        visualizerPrefs = DEFAULT_VISUALIZER_SYNC_PREFS,
        userRecipes = store.backupRows(),
    )

    /** A recipe imported from another app that this build can't make: kept whole on the new device too, and still listed. */
    @Test
    fun `an imported recipe Crema can't make yet survives a backup and a restore`() {
        val core = { f: String, j: String -> coffee.crema.core.recipeCall(f, j) }
        val file = """{"id":"local-example","name":"Example filter","dose_g":15,"ratio":"1:16","water_ratio":240,"pour_count":1,""" +
            """"pours":[{"id":0,"volume_ml":240,"temperature_c":93,"pattern":1,"flow_rate":3,"pause_s":0}]}"""
        val preview = coffee.crema.ui.recipes.RecipeShare.preview(core, file, emptyList(), emptyList(), emptyList()).getOrThrow()
        val doc = coffee.crema.ui.recipes.RecipeShare.apply(core, preview, coffee.crema.core.newRecipeId(), emptyList(), now).getOrThrow().recipes.single()
        val jsonl = withStore(tmp.newFolder("here")) { s ->
            s.load()
            assertTrue(s.putDoc(doc))
            backupBundleJsonl(snapshot(s), json, now, "test", "Android test").jsonl
        }
        val parsed = parseBackupBytes(jsonl.toByteArray(), json, now)
        SafeFile.resetForTest()
        withStore(tmp.newFolder("there")) { s ->
            s.load()
            assertTrue(s.restore(parsed.recipeRows, parsed.customMethods, emptyMap(), emptySet()))
            assertEquals(listOf(Json.parseToJsonElement(doc)), s.backupRows(), "as imported")
            assertEquals(listOf("Example filter" to "Crema can’t guide xBloom recipes yet"), s.unusable().map { it.name to it.unusable })
        }
    }

    @Test
    fun `every row rides a backup verbatim and restores as the same library`() {
        val here = tmp.newFolder("here")
        File(here, RecipeFileStore.FILE_NAME).writeText(fixture.readText())
        // A row from a newer Crema beside the migrated ones, and a tombstone (the fixture's a004).
        val (rows, jsonl) = withStore(here) { s ->
            s.load()
            s.awaitWrites()
            val lib = File(here, RecipeLibraryStore.LIBRARY_FILE)
            val withFuture = Json.parseToJsonElement(lib.readText()).jsonArray + Json.parseToJsonElement(FUTURE)
            lib.writeText(kotlinx.serialization.json.JsonArray(withFuture).toString())
            SafeFile.resetForTest()
            s.load()
            s.backupRows() to backupBundleJsonl(snapshot(s), json, now, "test", "Android test").jsonl
        }
        assertEquals(5, rows.size)
        assertTrue(jsonl.lines().count { it.contains("\"kind\":\"recipe\"") } == 5, jsonl)

        val parsed = parseBackupBytes(jsonl.toByteArray(), json, now)
        assertEquals(rows, parsed.recipeRows, "every row, as stored")
        val meta = assertNotNull(parsed.recipeMeta)
        assertEquals(A1, meta["defaults"]!!.jsonObject["aeropress"]!!.jsonPrimitive.content)
        assertEquals(listOf(MOKA), meta["hiddenBuiltins"]!!.jsonArray.map { it.jsonPrimitive.content })

        // Restored on another device: the same rows, the same default.
        val there = tmp.newFolder("there")
        SafeFile.resetForTest()
        withStore(there) { s ->
            s.load()
            val defaults = meta["defaults"]!!.jsonObject.mapValues { it.value.jsonPrimitive.content }
            assertTrue(s.restore(parsed.recipeRows, parsed.customMethods, defaults, setOf(MOKA)))
            assertEquals(A1, s.defaultFor("aeropress")?.id)
        }
        val restored = Json.parseToJsonElement(File(there, RecipeLibraryStore.LIBRARY_FILE).readText()).jsonArray
        // The same rows, less the last-used times the backup's defaults set again.
        fun strip(e: kotlinx.serialization.json.JsonElement) = JsonObject(e.jsonObject - "lastUsedAt")
        assertEquals(rows.map(::strip).toSet(), restored.map(::strip).toSet())
        assertEquals(Json.parseToJsonElement(FUTURE), restored.single { it.jsonObject["id"] == JsonPrimitive("recipe:future") })
    }

    @Test
    fun `an old backup's recipe lines restore, migrated in place`() {
        val parsed = parseBackupBytes(
            File("../../core/de1-domain/tests/fixtures/backup/android-backup.crema.jsonl").readBytes(), json, now,
        )
        assertEquals(listOf("recipe:android-copy"), parsed.recipeRows.map { it.jsonObject["id"]!!.jsonPrimitive.content })
        val dir = tmp.newFolder("old")
        withStore(dir) { s ->
            s.load()
            assertTrue(s.restore(parsed.recipeRows, parsed.customMethods, null, null))
            assertEquals("Android V60", s.get("recipe:android-copy")?.name)
        }
        val row = Json.parseToJsonElement(File(dir, RecipeLibraryStore.LIBRARY_FILE).readText()).jsonArray.single().jsonObject
        assertNotNull(row["v"], "migrated to the new shape")
    }

    /** X108: the built-in favorites ride `recipeMeta`; a restore's plan gives them back. */
    @Test
    fun `a favorite built-in is in the backup and restores with its rank`() {
        val jsonl = withStore(tmp.newFolder("here")) { s ->
            s.load()
            assertTrue(s.setFavorite(MOKA, true))
            backupBundleJsonl(snapshot(s), json, now, "test", "Android test").jsonl
        }
        val pins = assertNotNull(parseBackupBytes(jsonl.toByteArray(), json, now).recipeMeta)["builtinPins"]!!.jsonObject
        assertEquals(mapOf(MOKA to "0"), pins.mapValues { it.value.jsonPrimitive.content })
        SafeFile.resetForTest()
        withStore(tmp.newFolder("there")) { s ->
            s.load()
            assertTrue(s.restore(emptyList(), emptyList(), emptyMap(), emptySet(), mapOf(MOKA to 0u, "recipe:not-a-builtin" to 1u)))
            assertEquals(mapOf(MOKA to 0u), s.builtinFavorites)
        }
    }

    private companion object {
        const val A1 = "recipe:0193a1b2-0000-7000-8000-00000000a001"
        const val MOKA = "builtin:hoffmann-moka"
        const val FUTURE = """{"v":99,"id":"recipe:future","name":"From a newer Crema","parts":[1,2],"updatedAt":5}"""
    }
}
