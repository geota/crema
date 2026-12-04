package coffee.crema.beans

import java.io.File
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue

/** The photo file name is collision-free, and old names move to it (#722 review). */
class BeanImageStoreNamesTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test
    fun `ids that differ only in punctuation get different files`() {
        val ids = listOf("bean:a", "bean_a", "bean.a", "bean-a", "bean a", "bean:ä", "bean:á")
        assertEquals(ids.size, ids.map(BeanImageStore::sanitize).toSet().size, ids.map(BeanImageStore::sanitize).toString())
        assertEquals("bean_3a019e65a5-0001", BeanImageStore.sanitize("bean:019e65a5-0001"))
        for (id in ids) {
            val name = BeanImageStore.sanitize(id)
            assertTrue(name.all { it.isLetterOrDigit() && it.code < 128 || it == '-' || it == '_' }, name)
            assertFalse(name.startsWith("."), name)
        }
    }

    @Test
    fun `photos under the old names move to the new ones, the first claimant keeping a shared one`() {
        val dir = File(tmp.root, "bean-images").apply { mkdirs() }
        File(dir, "bean_1").writeText("one") // the old name of bean:1
        File(dir, "bean_a").writeText("a's") // the old name of both bean:a and bean_a
        BeanImageStore.migrateLegacyNamesIn(dir, listOf("bean:1", "bean:a", "bean_a"))
        assertEquals("one", File(dir, BeanImageStore.sanitize("bean:1")).readText())
        assertEquals("a's", File(dir, BeanImageStore.sanitize("bean:a")).readText(), "the first claimant keeps it")
        assertFalse(File(dir, BeanImageStore.sanitize("bean_a")).exists())
        assertFalse(File(dir, "bean_1").exists())
        assertNotEquals(BeanImageStore.sanitize("bean:a"), BeanImageStore.sanitize("bean_a"))
        // Again: nothing more moves.
        BeanImageStore.migrateLegacyNamesIn(dir, listOf("bean:1", "bean:a", "bean_a"))
        assertEquals(setOf(BeanImageStore.sanitize("bean:1"), BeanImageStore.sanitize("bean:a")), dir.list()!!.toSet())
    }
}
