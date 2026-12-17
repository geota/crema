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

    @Test
    fun `a full disk is told from other failures`() {
        assertTrue(SpaceReserve.isOutOfSpace(IOException("write failed: ENOSPC (No space left on device)")))
        assertTrue(SpaceReserve.isOutOfSpace(IllegalStateException("Recipe capture blocked", HistoryDbException.Full())))
        assertTrue(SpaceReserve.isOutOfSpace(android.database.sqlite.SQLiteFullException("database or disk is full")))
        assertFalse(SpaceReserve.isOutOfSpace(IOException("synthetic journal rename failure")))
        assertFalse(SpaceReserve.isOutOfSpace(IllegalStateException("Recipe capture blocked: stale")))
    }
}
