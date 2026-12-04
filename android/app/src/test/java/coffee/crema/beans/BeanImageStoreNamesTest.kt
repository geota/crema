package coffee.crema.beans

import java.io.File
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** The photo file name is collision-free, and old-named photos move to it once (#722 review). */
class BeanImageStoreNamesTest {
    @get:Rule val tmp = TemporaryFolder()

    private val legacy get() = File(tmp.root, "bean-images")
    private val v2 get() = File(tmp.root, "bean-images-v2")
    private val done get() = File(tmp.root, "bean-images-old")

    private fun migrate(ids: List<String>, log: MutableList<String> = mutableListOf(), stopAfter: Int? = null) =
        BeanImageStore.migrateLegacyNamesIn(legacy, v2, done, ids, { log += it }, stopAfter)

    private fun photo(id: String) = File(v2, BeanImageStore.sanitize(id)).takeIf { it.isFile }?.readText()

    @Test
    fun `ids that differ only in punctuation get different files`() {
        val ids = listOf("bean:a", "bean_a", "bean.a", "bean-a", "bean a", "bean:ä", "bean:á", "bean:3a-x", "bean:-x")
        assertEquals(ids.size, ids.map(BeanImageStore::sanitize).toSet().size, ids.map(BeanImageStore::sanitize).toString())
        assertEquals("bean_3a019e65a5-0001", BeanImageStore.sanitize("bean:019e65a5-0001"))
        for (id in ids) {
            val name = BeanImageStore.sanitize(id)
            assertTrue(name.all { (it.isLetterOrDigit() && it.code < 128) || it == '-' || it == '_' }, name)
        }
    }

    @Test
    fun `the reviewer's probe - an old name that equals another bag's new name moves to its own bag`() {
        // bean:3a-x's old name is bean_3a-x, which is bean:-x's new name.
        legacy.mkdirs()
        File(legacy, "bean_3a-x").writeText("A's")
        File(legacy, "bean_-x").writeText("B's")
        migrate(listOf("bean:3a-x", "bean:-x"))
        assertEquals("A's", photo("bean:3a-x"))
        assertEquals("B's", photo("bean:-x"))
        assertFalse(legacy.exists(), "done: the old folder is set aside")
        assertTrue(done.isDirectory)
    }

    @Test
    fun `a shared old file goes to the first claimant, and the log says so`() {
        legacy.mkdirs()
        File(legacy, "bean_a").writeText("a's") // the old name of both bean:a and bean_a
        File(legacy, "orphan").writeText("nobody's")
        val log = mutableListOf<String>()
        migrate(listOf("bean:a", "bean_a"), log)
        assertEquals("a's", photo("bean:a"))
        assertEquals(null, photo("bean_a"))
        assertTrue(log.single().contains("bean_a and bean:a shared one photo file"), log.toString())
        assertEquals("nobody's", File(done, "orphan").readText(), "an unclaimed file is kept aside, not deleted")
    }

    @Test
    fun `a crash part-way is finished by the next launch, and a later launch does nothing`() {
        legacy.mkdirs()
        val ids = listOf("bean:1", "bean:2", "bean:3")
        ids.forEachIndexed { i, id -> File(legacy, BeanImageStore.legacyName(id)).writeText("photo $i") }
        assertFailsWith<IllegalStateException> { migrate(ids, stopAfter = 1) }
        assertTrue(legacy.isDirectory, "not done yet")
        assertEquals("photo 0", photo("bean:1"))
        assertEquals(null, photo("bean:2"))
        // The next launch finishes the rest.
        migrate(ids)
        ids.forEachIndexed { i, id -> assertEquals("photo $i", photo(id), id) }
        assertFalse(legacy.exists())
        // A later launch, whatever the library: nothing moves or goes.
        File(v2, "leftover").writeText("x")
        migrate(listOf("bean:9"))
        assertEquals(setOf("leftover") + ids.map(BeanImageStore::sanitize), v2.list()!!.toSet())
    }

    @Test
    fun `with no bags the migration waits for a launch that has them`() {
        legacy.mkdirs()
        File(legacy, "bean_1").writeText("one")
        migrate(emptyList())
        assertTrue(File(legacy, "bean_1").isFile, "a library that loaded empty costs no photo")
        migrate(listOf("bean:1"))
        assertEquals("one", photo("bean:1"))
    }

    @Test
    fun `a second migration keeps the first one's kept-aside files`() {
        legacy.mkdirs()
        File(legacy, "orphan-1").writeText("kept by the first")
        migrate(listOf("bean:1"))
        assertEquals("kept by the first", File(done, "orphan-1").readText())
        // The old folder comes back (a downgrade, then an upgrade).
        legacy.mkdirs()
        File(legacy, "orphan-2").writeText("kept by the second")
        File(legacy, "bean_1").writeText("one")
        migrate(listOf("bean:1"))
        assertEquals("kept by the first", File(done, "orphan-1").readText(), "never deleted")
        assertEquals("kept by the second", File(tmp.root, "bean-images-old-2/orphan-2").readText())
        assertEquals("one", photo("bean:1"))
        assertFalse(legacy.exists())
    }
}
