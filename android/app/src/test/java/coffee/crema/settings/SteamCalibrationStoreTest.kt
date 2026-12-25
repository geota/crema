package coffee.crema.settings

import coffee.crema.persist.SafeFile
import coffee.crema.persist.SaveFloor
import java.io.File
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The steam calibration and its stops on disk (#848). */
class SteamCalibrationStoreTest {
    @get:Rule val tmp = TemporaryFolder()

    private val document = """{"v":1,"machines":{"4242":{"calibration":{"points":[]},"stops":[]}}}"""
    private fun file() = File(tmp.root, SteamCalibrationStore.FILE_NAME)

    @After fun tearDown() = SaveFloor.resetForTest()

    private suspend fun seeded(into: (String?) -> Unit = {}) = SteamCalibrationStore(tmp.root).also { it.seed(into) }

    @Test
    fun `a saved document comes back on the next start`() = runTest {
        var loaded: String? = "nothing asked"
        seeded { loaded = it }.also { assertNull(loaded, "a fresh install") }.save { document }
        seeded { loaded = it }
        assertEquals(document, loaded)
    }

    @Test
    fun `nothing is saved before the stored document is in the core`() = runTest {
        file().writeText(document)
        SafeFile.closeSaves(file()) // A new start: this file hasn't loaded.
        val store = SteamCalibrationStore(tmp.root)
        assertEquals(false, store.save { """{"v":1,"machines":{}}""" })
        assertEquals(document, file().readText())
    }

    @Test
    fun `a file that doesn't parse is kept aside and calibrating starts again`() = runTest {
        file().writeText("""{"v":1,"mach""")
        var loaded: String? = "nothing asked"
        val store = seeded { loaded = it }
        assertNull(loaded)
        assertTrue(tmp.root.listFiles()!!.any { ".corrupt-" in it.name }, "the old file is kept")
        assertTrue(store.save { document })
        assertEquals(document, file().readText())
    }

    @Test
    fun `erase leaves no copy`() = runTest {
        val store = seeded()
        store.save { document }
        store.save { document }
        assertTrue(store.erase())
        assertEquals(emptyList(), tmp.root.listFiles()!!.map { it.name })
    }
}
