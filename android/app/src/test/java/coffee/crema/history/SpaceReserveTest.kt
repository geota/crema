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
        val (file, released) = releaseDuringRefill(fail = false)
        assertTrue(released)
        assertFalse(file.exists())
    }

    /** The refill it waited on fails on space and deletes its own file: that
     * space is free too, so the capture still tries again (#1096 review). */
    @Test
    fun `a release that waited on a failed refill still frees space`() {
        val (file, released) = releaseDuringRefill(fail = true)
        assertTrue(released)
        assertFalse(file.exists())
    }

    /**
     * Park a refill after its first block, release from another thread, and
     * prove the release waited: it is blocked on the reserve's lock (never
     * finished) before the refill goes on. Then let the refill finish, or
     * fail as a full disk would.
     */
    private fun releaseDuringRefill(fail: Boolean): Pair<java.io.File, Boolean> {
        val writing = java.util.concurrent.CountDownLatch(1)
        val proceed = java.util.concurrent.CountDownLatch(1)
        val file = dir.root.resolve(SpaceReserve.FILE_NAME)
        val reserve = SpaceReserve(file, 4 * bytes, afterBlockForTest = {
            if (writing.count > 0) {
                writing.countDown()
                proceed.await(5, java.util.concurrent.TimeUnit.SECONDS)
                if (fail) throw IOException("write failed: ENOSPC (No space left on device)")
            }
        })
        val refill = Thread { reserve.ensure(Long.MAX_VALUE) }.apply { start() }
        assertTrue(writing.await(5, java.util.concurrent.TimeUnit.SECONDS))
        var released = false
        val capture = Thread { released = reserve.release() }.apply { start() }
        // Unserialised, the release finishes mid-write instead of blocking.
        val deadline = System.nanoTime() + 5_000_000_000L
        while (capture.state != Thread.State.BLOCKED && capture.state != Thread.State.TERMINATED && System.nanoTime() < deadline) Thread.sleep(1)
        assertEquals(Thread.State.BLOCKED, capture.state, "the release waits for the write")
        proceed.countDown()
        refill.join(5_000)
        capture.join(5_000)
        return file to released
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
