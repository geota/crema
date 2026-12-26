package coffee.crema.persist

import android.app.Application
import coffee.crema.MainSources
import coffee.crema.core.Container
import coffee.crema.core.ContainerShape
import coffee.crema.core.UsualScale
import coffee.crema.maintenance.defaultMaintenanceState
import coffee.crema.settings.AppPrefs
import coffee.crema.ui.BackupGate
import coffee.crema.ui.BackupSnapshot
import coffee.crema.ui.BrewLibraryUi
import coffee.crema.ui.MainUiState
import coffee.crema.ui.backupEnvelope
import coffee.crema.ui.beanViewOf
import coffee.crema.ui.containerViewOf
import coffee.crema.ui.coreJson
import coffee.crema.ui.roasterViewOf
import coffee.crema.ui.rowViewOf
import coffee.crema.visualizer.DEFAULT_VISUALIZER_SYNC_PREFS
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * The store registry ([Store]) lists every store the app keeps: a file name
 * the code keeps that isn't registered fails here, so Erase, safe mode's reset,
 * the backup and the restore, which iterate the registry, can't miss it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class StoreRegistryTest {

    /** A store's name as the code writes it: a file, folder or preferences name, by the constant or call that holds it. */
    private val namePatterns = listOf(
        Regex("""const val (?:\w+_)?(?:FILE|DIR|NAME|PREFS)(?:_\w+)?\s*=\s*"([^"$]+)""""),
        Regex("""getSharedPreferences\("([^"$]+)""""),
        Regex("""(?:filesDir|noBackupFilesDir)\b[^,\n]*,\s*"([^"$]+)""""),
    )

    /** What the code puts in the cache directory: the name in the call, or the constant that holds it. */
    private val cachePatterns = listOf(
        Regex("""File\([\w.()<>]*[cC]ache(?:Dir)?, (?:"\$?|)(\w[^"$),]*)"""),
        Regex("""createTempFile\("?([^"$),]+)"""),
    )
    private val constants by lazy {
        sources.flatMap { (_, text) -> Regex("""const val (\w+)\s*=\s*"([^"$]+)"""").findAll(text).map { it.groupValues[1] to it.groupValues[2] } }.toMap()
    }

    /** Names [cachePatterns] find that aren't the cache's own, and why. */
    private val notCached = mapOf(
        "photo-" to "inside saver/folder-input and saver/picker-input",
        "crema-drive-restore" to "DriveSync's default, for its tests: the app passes its own",
        "photo.cacheKey(edge" to "a photo inside saver/folder",
    )

    /** Names those patterns find that aren't a store of their own, and why. */
    private val notStores = mapOf(
        ".jsonl" to "a file extension (shot-captures)",
        "in" to "a replay line's direction, not a folder",
        "fileBackupAtMs" to "a key in the crema.backup preferences",
        "done.json" to "inside history-sqlite",
        "history.db" to "inside history-sqlite",
        "history-index.db" to "inside history-sqlite",
        "history-snapshot.db" to "inside history-sqlite",
        "history-snapshot-1.db" to "inside history-sqlite",
        "pending.jsonl" to "inside history-sqlite",
        "pending-refused.jsonl" to "inside history-sqlite",
    )

    private val sources = MainSources.kotlinFiles().filterNot { it.first.endsWith("persist/StoreRegistry.kt") }

    private fun registered(name: String): Boolean = Store.entries.any { store ->
        store.paths.any { p ->
            p.name == name || name.startsWith(p.name + "/") || p.name.startsWith("$name/") || (p.prefix && name.startsWith(p.name))
        }
    }

    @Test
    fun `every store name in the code is registered`() {
        val names = sources.flatMap { (path, text) -> namePatterns.flatMap { re -> re.findAll(text).map { it.groupValues[1] to path } } }
        val missing = names.filterNot { (name, _) -> registered(name) || name in notStores }
            .map { (name, path) -> "$name ($path)" }.distinct()
        assertEquals(emptyList(), missing, "a store the registry doesn't list: add its Store entry")
        val stale = notStores.keys.filterNot { n -> names.any { it.first == n } }
        assertEquals(emptyList(), stale, "no code names these any more: drop them from notStores")
    }

    /** A constant's value; a name as it is. One neither knows is reported as it's written. */
    private fun cacheName(written: String): String = constants.entries.firstOrNull { written.matches(Regex("${it.key}\\b.*")) }?.value ?: written

    @Test
    fun `every name the code puts in the cache is registered there`() {
        val names = sources.flatMap { (path, text) -> cachePatterns.flatMap { re -> re.findAll(text).map { cacheName(it.groupValues[1]) to path } } }
        assertTrue(names.size >= 10, "the patterns find the cache's names: $names")
        val cached = Store.entries.flatMap { it.paths }.filter { it.root == StoreRoot.CACHE }
        val missing = names.filterNot { (name, _) ->
            name in notCached || cached.any { it.name == name.trimEnd('/') || it.name.startsWith(name) || (it.prefix && name.startsWith(it.name)) }
        }.map { (name, path) -> "$name ($path)" }.distinct()
        assertEquals(emptyList(), missing, "a cache folder the registry doesn't list: add it to a Store, with the Eraser that clears it")
        assertEquals(emptyList(), notCached.keys.filterNot { n -> names.any { it.first == n } }, "no code names these any more")
    }

    /** [name] is in [code]: whole, or a folder's name beside the name of the one inside it. */
    private fun used(code: String, name: String): Boolean =
        "\"$name\"" in code || "\"$name/" in code ||
            ('/' in name && used(code, name.substringBeforeLast('/')) && "\"${name.substringAfterLast('/')}\"" in code)

    @Test
    fun `every registered name is one the code uses`() {
        val all = sources.joinToString("\n") { it.second }
        val unused = Store.entries.flatMap { s -> s.paths.map { s to it.name } }
            .filterNot { (_, name) -> used(all, name) }
            .map { (s, name) -> "$s: $name" }
        assertEquals(emptyList(), unused, "a registered name no code writes: a stale entry")
    }

    @Test
    fun `each store says what every operation does with it`() {
        for (store in Store.entries) {
            if (store.backup.isNotEmpty()) {
                assertTrue(store.restore != null, "$store is backed up: a restore must say where it lands")
            } else {
                assertTrue(store.why.isNotBlank(), "$store isn't backed up: say why")
            }
            if (store.erase == null) assertTrue(store.why.isNotBlank(), "Erase all data keeps $store: say why")
            store.restore?.health?.let { assertTrue(store.health, "$store reports its health to a restore, so its load records it") }
            assertTrue(store.paths.isNotEmpty(), "$store has no path")
        }
        assertEquals(Eraser.entries.toList(), Store.erasers, "an erase call no store needs")
        val names = Store.entries.flatMap { s -> s.paths.map { it.root to it.name } }
        assertEquals(names.distinct(), names, "two stores claim one path")
    }

    @Test
    fun `a backup checks every section a store fills, each on its own`() {
        val gone = 5L
        val container = Container(id = "container:example", name = "Example jug", emptyG = 180f, shape = ContainerShape.Jug, usualScale = UsualScale.Any, createdAt = 1L, updatedAt = 1L)
        val bean = coffee.crema.core.Bean(id = "b", name = "Example coffee", roasterId = "r", metadata = JsonNull, createdAt = 0L, updatedAt = 0L)
        val roaster = coffee.crema.core.Roaster(id = "r", name = "Example Roaster", notes = "", metadata = JsonNull, createdAt = 0L, updatedAt = 0L)
        val grinder = coffee.crema.core.Grinder(id = "grinder:example", name = "Example grinder", scale = coffee.crema.beans.DEFAULT_GRIND_SCALE, updatedAt = 1L)
        val method = coffee.crema.core.CustomBrewMethod(id = "custom:example", label = "Example", createdAt = 1, updatedAt = 1)
        fun gate(
            state: MainUiState = MainUiState(),
            customs: List<String> = emptyList(),
            pinned: Set<String> = emptySet(),
            recipes: Boolean = false,
            shots: Boolean = false,
            runs: Boolean = false,
            prefs: AppPrefs = AppPrefs(),
            visualizer: coffee.crema.core.VisualizerSyncPrefs = DEFAULT_VISUALIZER_SYNC_PREFS,
            flow: String? = null,
            deleted: List<coffee.crema.core.DeletedShot> = emptyList(),
            mqtt: JsonObject? = null,
            headlines: JsonObject? = null,
        ) = BackupGate(
            customs, state, pinned, emptySet(), if (recipes) listOf(JsonPrimitive("{}")) else emptyList(), shots, runs, prefs, coreJson,
            visualizer, flow, deleted, mqtt, headlines,
        )
        val fresh = defaultMaintenanceState(1_700_000_000_000L)

        // A device with only one section's data: by the section.
        val only = mapOf(
            BackupSection.PROFILES to gate(customs = listOf("""{"id":"c1"}""")),
            // A deletion alone, as the backup carries it (#1015).
            BackupSection.BEANS to gate(MainUiState(beans = beanViewOf(listOf(bean.copy(deletedAt = gone))))),
            BackupSection.ROASTERS to gate(MainUiState(roasters = roasterViewOf(listOf(roaster.copy(deletedAt = gone))))),
            BackupSection.GRINDERS to gate(MainUiState(grinders = rowViewOf(listOf(grinder)))),
            BackupSection.CONTAINERS to gate(MainUiState(containers = containerViewOf(listOf(container.copy(deletedAt = gone))))),
            BackupSection.SHOTS to gate(shots = true),
            BackupSection.RUNS to gate(runs = true),
            BackupSection.RECIPES to gate(recipes = true),
            BackupSection.CUSTOM_METHODS to gate(MainUiState(brewLibrary = BrewLibraryUi(customMethods = listOf(method)))),
            BackupSection.PROFILE_META to gate(pinned = setOf("builtin:a")),
            BackupSection.RECIPE_META to gate(MainUiState(brewLibrary = BrewLibraryUi(hiddenBuiltinRecipes = setOf("recipe:a")))),
            BackupSection.SETTINGS to gate(prefs = AppPrefs(themeMode = "light")),
            // Each once it differs from a new install (#1273), as on web.
            BackupSection.MAINTENANCE to gate(MainUiState(maintenance = fresh.copy(totalLitres = 5.0))),
            BackupSection.VISUALIZER_PREFS to gate(visualizer = DEFAULT_VISUALIZER_SYNC_PREFS.copy(includeNotes = true)),
            BackupSection.FLOW_CALIBRATION to gate(flow = """{"machines":{"1790":{"rows":[{"seq":1}],"nextSeq":2,"checks":{}}}}"""),
            BackupSection.DELETED_SHOTS to gate(deleted = listOf(coffee.crema.core.DeletedShot(completedAt = 1L, beanName = "placeholder bag", deletedAt = 2L))),
        )
        assertFalse(gate().holdsAnything(), "a new install has nothing to back up")
        assertTrue(gate(mqtt = JsonObject(emptyMap())).holds(BackupSection.SETTINGS), "MQTT set up counts with the settings (#1296)")
        assertTrue(gate(headlines = JsonObject(emptyMap())).holds(BackupSection.SETTINGS), "so do the saver's headlines (#830)")
        assertFalse(gate(MainUiState(maintenance = fresh)).holdsAnything(), "nor with its maintenance log stamped now")
        assertFalse(gate(flow = """{"machines":{"1790":{"rows":[],"nextSeq":1,"checks":{}}}}""").holdsAnything(), "nor with a ledger that has no rows")
        for (section in Store.backupSections) {
            val alone = only[section]
            if (alone == null) {
                assertFalse(gate().holds(section), "$section is checked only with what it belongs to")
                continue
            }
            assertTrue(alone.holds(section), "$section alone")
            assertTrue(alone.holdsAnything(), "a device with only $section backs up")
        }
        // Each section the envelope carries is in it; the walk adds the shots and runs, the zip the photos.
        val envelope = backupEnvelope(
            BackupSnapshot(
                customs = emptyList(), state = MainUiState(), pinned = emptySet(), hidden = emptySet(), prefs = AppPrefs(),
                visualizerPrefs = DEFAULT_VISUALIZER_SYNC_PREFS, userRecipes = emptyList(), full = { error("no shots") },
                flowCalibration = "{}",
            ),
            coreJson,
        )
        val walked = setOf(BackupSection.SHOTS, BackupSection.RUNS, BackupSection.PHOTOS)
        assertEquals(emptyList(), (Store.backupSections - walked).map { it.key }.filterNot { it in envelope }, "a section the envelope leaves out")
    }

    @Test
    fun `a maintenance log counts once it differs from a new install`() {
        val fresh = defaultMaintenanceState(1_700_000_000_000L)
        assertTrue(coffee.crema.ui.maintenanceIsFresh(fresh, coreJson), "stamped at its own now")
        assertTrue(coffee.crema.ui.maintenanceIsFresh(defaultMaintenanceState(0L), coreJson))
        val changed = mapOf(
            "a task marked done" to fresh.copy(cleanAtMs = fresh.cleanAtMs - 60_000),
            "water counted" to fresh.copy(totalLitres = 0.5),
            "a shot counted" to fresh.copy(shotCount = 1u),
            "an interval changed" to fresh.copy(cleanIntervalHours = fresh.cleanIntervalHours + 24),
            "a reminder off" to fresh.copy(filterEnabled = false),
        )
        for ((what, state) in changed) assertFalse(coffee.crema.ui.maintenanceIsFresh(state, coreJson), what)
    }

    /** Each part of a restore plan names, for Drive's pre-damage copy, every store holding the section it writes (#1273: a grinders-only restore named none). */
    @Test
    fun `a plan part that writes a section names every store that holds it`() {
        val partOf = mapOf(
            BackupSection.PROFILES to PlanPart.PROFILES, BackupSection.BEANS to PlanPart.BEANS,
            BackupSection.ROASTERS to PlanPart.ROASTERS, BackupSection.GRINDERS to PlanPart.GRINDERS,
            BackupSection.CONTAINERS to PlanPart.CONTAINERS, BackupSection.RECIPES to PlanPart.RECIPES,
            BackupSection.CUSTOM_METHODS to PlanPart.CUSTOM_METHODS, BackupSection.RECIPE_META to PlanPart.RECIPE_META,
            BackupSection.PROFILE_META to PlanPart.PROFILE_META, BackupSection.SETTINGS to PlanPart.SETTINGS,
            BackupSection.MAINTENANCE to PlanPart.MAINTENANCE,
        )
        assertEquals(PlanPart.entries.toSet(), partOf.values.toSet(), "a plan part with no section")
        val missing = Store.entries.flatMap { store ->
            store.backup.mapNotNull(partOf::get).filterNot { it in store.restore?.writtenBy.orEmpty() }.map { "$store: $it" }
        }
        assertEquals(emptyList(), missing, "a store a plan part writes that it doesn't name")
    }
}
