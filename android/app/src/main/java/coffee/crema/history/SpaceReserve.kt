package coffee.crema.history

import android.database.sqlite.SQLiteFullException
import coffee.crema.core.HistoryDbException
import java.io.File
import java.io.FileOutputStream

/*
 * Room held back for recipe capture delivery on a full disk (#1059). A shot
 * can reach the recipe capture inbox with too little space left for its
 * delivery (the journal, the history row, the bag's save). Until it lands,
 * the one writer fence keeps out every history delete and Free up space, so
 * nothing in Crema could free the space it needs. This file holds a few MB
 * while there is room to spare; a delivery that fails on space deletes it
 * and tries once more, with the inbox entry kept as it was.
 *
 * Not user data: no backup carries it and nothing reads it.
 */
internal class SpaceReserve(
    private val file: File,
    private val bytes: Long = BYTES,
    /** Test seam: runs after each block [ensure] writes, the file still open. */
    private val afterBlockForTest: () -> Unit = {},
) {
    /** Whether the reserve is on disk at full size. */
    val held: Boolean get() = file.length() == bytes

    /**
     * Write the reserve when it isn't held and [freeBytes] leaves [MIN_LEFT]
     * after it: it never takes the last of the disk. Best effort: a failed
     * write leaves no partial file. Whether it is held now.
     */
    fun ensure(freeBytes: Long): Boolean = synchronized(LOCK) {
        if (held) return true
        if (freeBytes < bytes + MIN_LEFT) return false
        runCatching {
            FileOutputStream(file).use { out ->
                val block = ByteArray(BLOCK)
                var left = bytes
                while (left > 0) {
                    val n = minOf(left, BLOCK.toLong()).toInt()
                    out.write(block, 0, n)
                    left -= n
                    afterBlockForTest()
                }
                out.flush()
                out.fd.sync()
            }
            true
        }.getOrElse {
            file.delete()
            false
        }
    }

    /**
     * Delete the reserve: true when it held space and that space is free now.
     * Never while [ensure] has it open: that write finishes first. A write
     * that then fails (the disk filled under it) deletes its own file, and
     * the space it took is free just the same: still true, so the capture
     * waiting on it tries again (#1096 review).
     */
    fun release(): Boolean {
        // Before the wait: a file here now is space the capture may get back.
        val present = file.length() > 0
        return synchronized(LOCK) {
            val deleted = file.length() > 0 && file.delete()
            deleted || present && !file.exists()
        }
    }

    companion object {
        const val FILE_NAME = "recipeCaptureReserve.bin"
        /** Enough for a few deliveries: journal envelopes, the rows' SQLite pages and the bag file's save. */
        const val BYTES = 8 * StorageSpace.MB
        /** Never written when less than this would be left after it. */
        const val MIN_LEFT = 32 * StorageSpace.MB
        private const val BLOCK = 64 * 1024

        /**
         * One writer or deleter at a time. A delete while [ensure] still has
         * the file open frees nothing until the write closes it, so a capture
         * that deleted it and tried again at once would still find the disk
         * full (#1086). [release] waits for a write in progress instead: at
         * most one reserve's write and sync. One for the process, as there is
         * one reserve file: a refill an earlier ViewModel started is covered.
         */
        private val LOCK = Any()

        /**
         * Whether [e] (or a cause) is a full disk: the history database's
         * `Full`, SQLite's, or the kernel's ENOSPC on a file write.
         */
        fun isOutOfSpace(e: Throwable): Boolean = generateSequence(e) { it.cause }.take(16).any { t ->
            t is HistoryDbException.Full || t is SQLiteFullException ||
                t.message?.let { "ENOSPC" in it || "No space left" in it } == true
        }
    }
}
