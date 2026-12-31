package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import coffee.crema.diag.SafeMode
import coffee.crema.history.HistoryStore
import coffee.crema.persist.ResetRule
import coffee.crema.persist.SafeFile
import coffee.crema.persist.SaveFloor
import coffee.crema.persist.Store
import coffee.crema.persist.StorePath
import coffee.crema.persist.StoreRoot
import coffee.crema.persist.Stores
import coffee.crema.settings.AppPrefs
import coffee.crema.ui.RemoteFixture.Companion.savedPrefs
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * Each whole-app operation covers every store the registry ([Store]) lists:
 * Erase all data deletes each one it says it erases and keeps the rest, safe
 * mode's reset forgets every remembered device, and a restore is told every
 * store's health. Anything the app leaves on disk is a registered store.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class StoreRegistryVmTest {
    private var store = ViewModelStore()
    private val app: Application get() = ApplicationProvider.getApplicationContext()

    @Before fun reset() {
        SafeFile.resetForTest()
        Stores.resetForTest()
        SaveFloor.resetForTest()
        runBlocking { HistoryStore(app, coreJson).erase() }
    }

    @After fun tearDown() = VmHarness.end(store)

    private fun launch(): MainViewModel {
        VmHarness.end(store)
        store = ViewModelStore()
        return VmHarness.build(store).also { VmHarness.idle(); VmHarness.awaitStartupLoaded(it) }
    }

    private fun rootOf(root: StoreRoot): File? = when (root) {
        StoreRoot.FILES -> app.filesDir
        StoreRoot.NO_BACKUP -> app.noBackupFilesDir
        StoreRoot.DATABASES -> File(app.filesDir.parentFile, "databases")
        StoreRoot.EXTERNAL -> app.getExternalFilesDir(null)
        StoreRoot.CACHE -> app.cacheDir
        StoreRoot.SHARED_PREFS -> null
    }

    private fun prefsOf(path: StorePath) = app.getSharedPreferences(path.name, 0)

    /** Something at [path], unless the store already keeps something there. */
    private fun plant(path: StorePath) {
        val root = rootOf(path.root)
        if (root == null) {
            prefsOf(path).edit().putString("planted", "x").commit()
            return
        }
        val at = File(root, path.name)
        if (path.dir) {
            at.mkdirs()
            // Named as the screensaver names its inputs: it deletes only those there.
            File(at, "photo-planted.input").writeText("x")
        } else if (!at.exists()) {
            at.parentFile?.mkdirs()
            at.writeText(if (at.name.endsWith(".json")) "{}" else "x")
        }
    }

    /** Whether anything is left at [path]. */
    private fun held(path: StorePath): Boolean {
        val root = rootOf(path.root) ?: return prefsOf(path).all.isNotEmpty()
        val at = File(root, path.name)
        return if (path.dir) at.walkTopDown().any { it.isFile } else at.exists()
    }

    /** Every name left in the app's folders that no store registers (a copy of a store file is its store's). */
    private fun unregistered(): List<String> = StoreRoot.entries.flatMap { root ->
        val dir = rootOf(root) ?: return@flatMap emptyList()
        (dir.list() ?: emptyArray()).filterNot { name ->
            val base = name.substringBefore(".corrupt-").removeSuffix(".bak").removeSuffix(".tmp")
            Store.entries.any { s -> s.paths.any { it.root == root && (it.name.substringBefore('/') == base || (it.prefix && base.startsWith(it.name))) } }
        }.map { "$root/$it" }
    }

    @Test
    fun `Erase all data deletes every store it erases and keeps the rest`() {
        val vm = launch()
        Store.entries.flatMap { it.paths }.forEach(::plant)
        assertEquals(emptyList(), unregistered(), "something the app keeps that isn't a registered store")

        VmHarness.awaitJob("the erase", vm.eraseAll())
        VmHarness.idle()
        assertTrue(MainViewModel.ERASED in vm.ui.value.userMessages, "everything erased: ${VmHarness.log(vm).filter { "Erase" in it }}")

        for (s in Store.entries) {
            for (path in s.paths) {
                val kept = s.erase == null || s.reseeds
                assertEquals(kept, held(path), "$s: ${path.name} ${if (kept) "kept" else "erased"}")
            }
        }
        assertEquals(emptyList(), unregistered(), "after the erase")
    }

    private fun localState(vm: MainViewModel) = VmHarness.onMain("the local state") {
        VmHarness.library(vm).restoreSink(
            LibraryController.RestoreDeps(
                machineBusy = { false },
                totalLitres = { 0.0 },
                restoreRecipes = { _, _, _, _, _ -> true },
                restoreSettings = { true },
                restoreMaintenance = { true },
            ),
        ).localState()
    }

    @Test
    fun `a store file the erase couldn't delete is reported, and a restore refuses its store`() {
        val vm = launch()
        // A kept-aside copy that is a folder with a file in it: the erase can't delete it (#1015).
        File(app.filesDir, "customProfiles.json.corrupt-1").apply { mkdirs() }.resolve("held").writeText("x")

        VmHarness.awaitJob("the erase", vm.eraseAll())
        VmHarness.idle()

        assertTrue(VmHarness.log(vm).any { "Erase: couldn't delete" in it && "customProfiles.json" in it }, "reported: ${VmHarness.log(vm).filter { "Erase" in it }}")
        assertEquals(coffee.crema.persist.StoreHealth.UNAVAILABLE, Stores.health(File(app.filesDir, "customProfiles.json")))
        val profiles = localState(vm).health.single { it.store == "profiles" }
        assertEquals(coffee.crema.core.LocalHealth.Unavailable, profiles.health)
    }

    @Test
    fun `a history whose curve folder can't be listed isn't counted as erased`() {
        // A file where the folder goes: it can't be listed, and it stays (#1015).
        File(app.filesDir, "shot-series").writeText("x")
        val stayed = runBlocking { HistoryStore(app, coreJson).erase() }
        assertEquals(listOf("shot-series"), stayed)
    }

    @Test
    fun `safe mode's reset forgets every remembered device in each store that has them`() {
        // Every remembered address the settings have, set: a new one is forgotten too (#1146).
        val exempt = mapOf("grinderLinkedAddress" to "the grinder record's link, never connected by itself")
        val addresses = AppPrefs.serializer().descriptor.let { d -> (0 until d.elementsCount).map(d::getElementName) }.filter { it.endsWith("Address") }
        val planted = coreJson.decodeFromJsonElement(
            AppPrefs.serializer(),
            JsonObject(coreJson.encodeToJsonElement(AppPrefs.serializer(), AppPrefs(themeMode = "light")) as JsonObject +
                addresses.associateWith { JsonPrimitive("AA:BB:CC:DD:EE:0${addresses.indexOf(it)}") }),
        )
        RemoteFixture.writePrefs(planted)
        assertTrue(Store.entries.any { it.reset == ResetRule.FORGETS_DEVICES })

        runBlocking { SafeMode.resetDevices(app) }

        val after = coreJson.encodeToJsonElement(AppPrefs.serializer(), savedPrefs()) as JsonObject
        val before = coreJson.encodeToJsonElement(AppPrefs.serializer(), planted) as JsonObject
        for (name in addresses) {
            val expected = if (name in exempt) before[name] else null
            assertEquals(expected, after[name]?.takeUnless { it is kotlinx.serialization.json.JsonNull }, "$name after the reset")
        }
        assertEquals("light", savedPrefs().themeMode, "the rest stays")
    }

    @Test
    fun `a restore is told the health of every store the registry reports, damaged ones too`() {
        val reported = Store.restoreHealth
        assertEquals(
            listOf("shots", "beans", "profiles", "recipes", "customMethods", "recipeMeta", "settings", "maintenance", "profileMeta", "profileMeta", "flowCalibration"),
            reported.map { it.restore!!.health },
        )
        // Each one's file unreadable, the history's aside (it has its own tests).
        for (s in reported - Store.SHOT_HISTORY) File(app.filesDir, s.healthFile).writeText("{ not json")
        val local = localState(launch())
        assertEquals(reported.map { it.restore!!.health }, local.health.map { it.store })
        // Each as its own load recorded it: damaged, or fresh where the store set the file aside and started over.
        for ((s, h) in reported.zip(local.health)) {
            if (s == Store.SHOT_HISTORY) continue
            val recorded = Stores.health(File(app.filesDir, s.healthFile))
            assertTrue(recorded != coffee.crema.persist.StoreHealth.LOADING, "$s's load records its health")
            assertEquals(recorded.name, h.health.name.uppercase(), "$s")
        }
        assertTrue(local.health.count { it.health == coffee.crema.core.LocalHealth.Damaged } >= 5, "damage reaches the plan: ${local.health}")
    }
}
