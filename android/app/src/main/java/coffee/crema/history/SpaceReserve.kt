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
internal class SpaceReserve(private val file: File, private val bytes: Long = BYTES) {
    /** Whether the reserve is on disk at full size. */
    val held: Boolean get() = file.length() == bytes

    /**
     * Write the reserve when it isn't held and [freeBytes] leaves [MIN_LEFT]
     * after it: it never takes the last of the disk. Best effort: a failed
     * write leaves no partial file. Whether it is held now.
     */
    fun ensure(freeBytes: Long): Boolean {
        if (held) return true
        if (freeBytes < bytes + MIN_LEFT) return false
        return runCatching {
            FileOutputStream(file).use { out ->
                val block = ByteArray(BLOCK)
                var left = bytes
                while (left > 0) {
                    val n = minOf(left, BLOCK.toLong()).toInt()
                    out.write(block, 0, n)
                    left -= n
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

    /** Delete the reserve: true when it held space and that space is free now. */
    fun release(): Boolean = file.exists() && file.length() > 0 && file.delete()

    companion object {
        const val FILE_NAME = "recipeCaptureReserve.bin"
        /** Enough for a few deliveries: journal envelopes, the rows' SQLite pages and the bag file's save. */
        const val BYTES = 8 * StorageSpace.MB
        /** Never written when less than this would be left after it. */
        const val MIN_LEFT = 32 * StorageSpace.MB
        private const val BLOCK = 64 * 1024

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
