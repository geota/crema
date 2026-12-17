package coffee.crema.history

import coffee.crema.core.HistoryDbException
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.IOException
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** The recipe capture delivery's space reserve (#1059). */
class SpaceReserveTest {
    @get:Rule val dir = TemporaryFolder()

    private val bytes = 64 * 1024L
    private fun reserve() = SpaceReserve(dir.root.resolve(SpaceReserve.FILE_NAME), bytes)

    @Test
    fun `it is written only with room to spare, and released once`() {
        val reserve = reserve()
        assertFalse(reserve.ensure(bytes + SpaceReserve.MIN_LEFT - 1), "never the last of the disk")
        assertFalse(dir.root.resolve(SpaceReserve.FILE_NAME).exists())
        assertTrue(reserve.ensure(bytes + SpaceReserve.MIN_LEFT))
        assertEquals(bytes, dir.root.resolve(SpaceReserve.FILE_NAME).length())
        assertTrue(reserve.held)
        assertTrue(reserve.release())
        assertFalse(reserve.held)
        assertFalse(reserve.release(), "nothing left to release")
    }

    /** The reserve holds real blocks, not a sparse file: releasing it frees them (#1082 review). */
    @Test
    fun `its blocks are allocated`() {
        val file = dir.root.resolve(SpaceReserve.FILE_NAME)
        val reserve = SpaceReserve(file, 4 * StorageSpace.MB)
        assertTrue(reserve.ensure(Long.MAX_VALUE))
        val du = runCatching {
            ProcessBuilder("du", "-k", file.path).start().inputStream.bufferedReader().readText().trim().split(Regex("\\s+")).first().toLong()
        }.getOrNull()
        org.junit.Assume.assumeTrue("needs du", du != null)
        assertTrue(du!! >= 4 * 1024, "allocated: $du KiB")
    }

    /**
     * A capture that releases the reserve while the background refill still
     * writes it (#1086): deleted then, its blocks stay taken until the write
     * closes the file, and the capture's retry finds the disk as full as
     * before. The release waits for the write, so what it frees is free.
     */
    @Test
    fun `a release waits for a write in progress, so the space it frees is free`() {
        val writing = java.util.concurrent.CountDownLatch(1)
        val proceed = java.util.concurrent.CountDownLatch(1)
        val order = java.util.concurrent.ConcurrentLinkedQueue<String>()
        val file = dir.root.resolve(SpaceReserve.FILE_NAME)
        val reserve = SpaceReserve(file, 4 * bytes, afterBlockForTest = {
            if (writing.count > 0) {
                writing.countDown()
                proceed.await(5, java.util.concurrent.TimeUnit.SECONDS)
            }
        })
        val refill = Thread { reserve.ensure(Long.MAX_VALUE); order += "written" }.apply { start() }
        assertTrue(writing.await(5, java.util.concurrent.TimeUnit.SECONDS))
        var released = false
        val capture = Thread { released = reserve.release(); order += "released" }.apply { start() }
        // Unserialised, the delete lands here, mid-write.
        capture.join(300)
        proceed.countDown()
        refill.join(5_000)
        capture.join(5_000)
        assertEquals(listOf("written", "released"), order.toList())
        assertTrue(released)
        assertFalse(file.exists())
    }

    @Test
    fun `a full disk is told from other failures`() {
        assertTrue(SpaceReserve.isOutOfSpace(IOException("write failed: ENOSPC (No space left on device)")))
        assertTrue(SpaceReserve.isOutOfSpace(IllegalStateException("Recipe capture blocked", HistoryDbException.Full())))
        assertTrue(SpaceReserve.isOutOfSpace(android.database.sqlite.SQLiteFullException("database or disk is full")))
        assertFalse(SpaceReserve.isOutOfSpace(IOException("synthetic journal rename failure")))
        assertFalse(SpaceReserve.isOutOfSpace(IllegalStateException("Recipe capture blocked: stale")))
    }
}
