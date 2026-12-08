package coffee.crema.ui

import org.junit.Test
import java.nio.file.Files
import kotlin.test.assertEquals

/** A share never removes a file a receiving app may still be reading (#704). */
class SharedFilePruneTest {
    @Test
    fun `only shares older than the keep window go`() {
        val share = Files.createTempDirectory("share").toFile()
        val now = 10_000_000_000L
        val old = java.io.File(share, "old").apply { mkdirs(); java.io.File(this, "a.zip").writeText("a"); setLastModified(now - SHARED_FILE_KEEP_MS - 1) }
        val recent = java.io.File(share, "recent").apply { mkdirs(); java.io.File(this, "a.zip").writeText("b"); setLastModified(now - 1_000) }
        pruneShared(share, now)
        assertEquals(listOf("recent"), share.list()!!.toList())
        assertEquals(false, old.exists())
        assertEquals(true, recent.exists())
        share.deleteRecursively()
    }
}
