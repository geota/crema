package coffee.crema.persist

import java.io.OutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * The Android shell's one zip writer for whole-file exports (#613, #604 G6):
 * the bean library and Beanconqueror archives and the in-memory backup zip all
 * write through [writeZip], so the archives share one implementation. The only
 * other writer is the streaming backup (`ui/BackupStream.kt`), which writes a
 * history too large to hold in memory one line at a time; the CI grep
 * (`scripts/check-android-exports.sh`) holds that line.
 *
 * [entries] are written in order, each name once (a repeated name throws
 * [IllegalArgumentException]); [timeMs] stamps every entry (a fixed time
 * gives the same bytes for the same data). [out] is closed.
 */
fun writeZip(out: OutputStream, entries: Iterable<Pair<String, ByteArray>>, timeMs: Long? = null) {
    val written = HashSet<String>()
    ZipOutputStream(out).use { zip ->
        for ((name, bytes) in entries) {
            // Never a second entry of one name (#704): a photo named after the
            // main document, or another photo, must not replace it.
            require(written.add(name)) { "The archive already holds $name; it can't be written twice." }
            zip.putNextEntry(ZipEntry(name).apply { if (timeMs != null) time = timeMs })
            zip.write(bytes)
            zip.closeEntry()
        }
    }
}
