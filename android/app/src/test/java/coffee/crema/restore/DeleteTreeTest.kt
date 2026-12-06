package coffee.crema.restore

import java.io.File
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** [deleteTree]: a restore stage's delete, which a vanished tree or a link can't trip. */
class DeleteTreeTest {
    @Test
    fun aTreeGoesWhole() {
        val root = Files.createTempDirectory("delete-tree").toFile()
        File(root, "a/b").mkdirs()
        File(root, "a/b/photo").writeBytes(byteArrayOf(1))
        File(root, "incoming.crema").writeBytes(byteArrayOf(2))
        assertTrue(deleteTree(root))
        assertFalse(root.exists())
    }

    @Test
    fun aTreeAlreadyGoneIsNoError() {
        val root = Files.createTempDirectory("delete-tree").toFile()
        assertTrue(root.delete())
        assertTrue(deleteTree(root))
    }

    @Test
    fun aLinkIsRemovedNotFollowed() {
        val outside = Files.createTempDirectory("delete-tree-outside").toFile()
        val kept = File(outside, "kept").apply { writeBytes(byteArrayOf(3)) }
        val root = Files.createTempDirectory("delete-tree").toFile()
        Files.createSymbolicLink(File(root, "link").toPath(), outside.toPath())
        try {
            assertTrue(deleteTree(root))
            assertFalse(root.exists())
            assertTrue(kept.exists(), "the link's target and what is in it stay")
        } finally {
            outside.deleteRecursively()
        }
    }
}
