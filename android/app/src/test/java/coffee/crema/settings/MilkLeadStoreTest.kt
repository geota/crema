package coffee.crema.settings

import coffee.crema.core.CremaBridge
import java.io.File
import kotlinx.coroutines.test.runTest
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The learned thermometer leads on disk (#853, owner decision P5). */
class MilkLeadStoreTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun store() = MilkLeadStore(tmp.root)
    private fun file() = File(tmp.root, MilkLeadStore.FILE_NAME)

    @Test
    fun `the document is replaced whole and loads into a new core`() = runTest {
        assertNull(store().load(), "a fresh install")
        // The core's own document, whatever is in it.
        val document = CremaBridge().milkLeadJson()
        store().save("""{"an":"older one"}""")
        store().save(document)
        assertEquals(document, store().load())
        val next = CremaBridge()
        next.loadMilkLeadJson(store().load())
        assertEquals(document, next.milkLeadJson())
    }

    @Test
    fun `one that doesn't parse loads as none`() = runTest {
        file().writeText("{\"cut sho")
        assertNull(store().load())
    }

    @Test
    fun `erase leaves no copy`() = runTest {
        store().save("{}")
        store().save("""{"again":true}""")
        assertTrue(file().exists())
        store().erase()
        assertEquals(emptyList(), tmp.root.listFiles().orEmpty().map { it.name }.filter { it.startsWith("milkLead") })
    }
}
