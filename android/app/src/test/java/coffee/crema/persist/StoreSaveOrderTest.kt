package coffee.crema.persist

import android.content.ContextWrapper
import coffee.crema.brew.RecipeLibraryStore
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import coffee.crema.maintenance.MaintenanceStore
import coffee.crema.profiles.HiddenProfileStore
import coffee.crema.profiles.PinnedProfileStore
import coffee.crema.settings.SawModelStore
import coffee.crema.ui.coreJson
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse

/**
 * Two saves in a row, as a screen makes them: each store must end up holding the
 * second, not only hold a file. Each save starts on the caller's thread, as
 * `viewModelScope.launch` does on Main. Out of order this was a few rounds in a
 * hundred, so every test runs [ROUNDS].
 */
class StoreSaveOrderTest {
    @org.junit.Before fun openStoreSaves() {
        coffee.crema.persist.SafeFile.openAllForTest()
        // These cover the history's legacy backend (shots.json), which runs when the move to shots.db fails (#310 P3a).
        coffee.crema.history.HistoryStore.legacyOnlyForTest = true
    }

    @org.junit.After fun sqlAgain() {
        coffee.crema.history.HistoryStore.legacyOnlyForTest = false
    }

    @get:Rule val tmp = TemporaryFolder()

    private val context by lazy {
        object : ContextWrapper(null) {
            override fun getFilesDir(): File = tmp.root
        }
    }

    private suspend fun inARow(vararg saves: suspend () -> Unit) = coroutineScope {
        saves.forEach { save -> launch(start = CoroutineStart.UNDISPATCHED) { save() } }
    }

    private fun method(id: String) = coffee.crema.core.CustomBrewMethod(id = "custom:$id", label = id, createdAt = 1, updatedAt = 1)

    /** The recipe library's own saves: each change queues its write, in call order. */
    @Test
    fun `the last brewing-method save wins`() = runBlocking {
        repeat(ROUNDS) { round ->
            coroutineScope {
                val store = RecipeLibraryStore(tmp.root, this)
                store.setCustomMethods(listOf(method("old-$round")))
                store.setCustomMethods(listOf(method("new-$round")))
                store.awaitWrites()
            }
            val again = RecipeLibraryStore(tmp.root, this)
            again.load()
            assertEquals(listOf("custom:new-$round"), again.customMethods.map { it.id })
        }
    }

    @Test
    fun `an erase after two brewing-method saves leaves nothing`() = runBlocking {
        repeat(ROUNDS) {
            coroutineScope {
                val store = RecipeLibraryStore(tmp.root, this)
                store.setCustomMethods(listOf(method("a")))
                store.setCustomMethods(listOf(method("b")))
                store.erase()
            }
            assertFalse(File(tmp.root, RecipeLibraryStore.METHODS_FILE).exists())
        }
    }

    @Test
    fun `the last pinned save wins`() = runBlocking {
        val store = PinnedProfileStore(context, coreJson)
        repeat(ROUNDS) { round ->
            inARow({ store.save(setOf("old-$round")) }, { store.save(setOf("new-$round")) })
            assertEquals(setOf("new-$round"), store.load())
        }
    }

    @Test
    fun `the last hidden save wins`() = runBlocking {
        val store = HiddenProfileStore(context, coreJson)
        repeat(ROUNDS) { round ->
            inARow({ store.save(setOf("old-$round")) }, { store.save(setOf("new-$round")) })
            assertEquals(setOf("new-$round"), store.load())
        }
    }

    @Test
    fun `the last maintenance save wins`() = runBlocking {
        val store = MaintenanceStore(context, coreJson)
        val state = coffee.crema.maintenance.defaultMaintenanceState(1L)
        repeat(ROUNDS) { round ->
            val old = state.copy(cleanAtMs = round.toLong())
            val new = state.copy(cleanAtMs = round + 1_000_000L)
            inARow({ store.save(old) }, { store.save(new) })
            assertEquals(new.cleanAtMs, store.load().cleanAtMs)
        }
    }

    @Test
    fun `the last SAW save wins`() = runBlocking {
        val store = SawModelStore(tmp.root)
        store.seed({ """{"type":"Absent"}""" }, {})
        repeat(ROUNDS) { round ->
            inARow({ store.save("old-$round") }, { store.save("new-$round") })
            assertEquals("new-$round", store.load())
        }
    }

    private fun shot(id: String) = StoredShot(id = id, completedAtMs = 1, durationMs = 1)

    @Test
    fun `the last history save wins`() = runBlocking {
        val store = HistoryStore(context, coreJson)
        repeat(ROUNDS) { round ->
            inARow({ store.save(listOf(shot("old-$round"))) }, { store.save(listOf(shot("new-$round"))) })
            assertEquals(listOf("new-$round"), store.loadRows().map { it.id })
        }
    }

    @Test
    fun `an erase after a history save leaves nothing`() = runBlocking {
        val store = HistoryStore(context, coreJson)
        repeat(ROUNDS) {
            inARow({ store.save(listOf(shot("a"))) }, { store.erase() })
            assertFalse(File(tmp.root, "shots.json").exists())
        }
    }

    private companion object {
        const val ROUNDS = 300
    }
}
