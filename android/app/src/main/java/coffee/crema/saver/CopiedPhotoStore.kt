package coffee.crema.saver

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.UUID

/** Which picker entry point the user used, not a claim about the provider's
 *  authority or what account a system picker may have displayed. */
internal enum class PickedPhotoSource(val directory: String) {
    Device("device"), GooglePhotos("google-photos"),
}

internal data class CopiedPhoto(
    val source: PickedPhotoSource,
    val id: UUID,
    val addedAtMs: Long,
    val bytes: Long,
) : SaverPhoto {
    override val photoTime get() = addedAtMs
}

internal data class PhotoImportResult(
    val added: Int = 0,
    val unreadable: Int = 0,
    val overLimit: Int = 0,
    val writeFailed: Int = 0,
) {
    val processed get() = added + unreadable + overLimit + writeFailed
    fun summary(total: Int): String = listOfNotNull(
        "Added $added of $total photos",
        "$overLimit over the 200 photos / 150 MB limit".takeIf { overLimit > 0 },
        "$unreadable unreadable or too large".takeIf { unreadable > 0 },
        "$writeFailed couldn't be saved".takeIf { writeFailed > 0 },
        "${total - processed} cancelled".takeIf { processed < total },
    ).joinToString(" · ")
}

internal const val COPIED_PHOTO_CAP = 200
internal const val COPIED_PHOTO_BYTES = 150L * 1024 * 1024

/** Private, one-time copies from either system photo-picker entry (D7).
 *  Files themselves are the small index, with generated ids and source tags;
 *  there is no second durable index that can get out of sync with the bytes.
 *  No original URI, EXIF, or account metadata is retained. Both source groups
 *  share the count and byte caps. Neither belongs to an app/device backup (D1).
 */
internal class CopiedPhotoStore(context: Context) {
    private val app = context.applicationContext
    private val root = File(app.noBackupFilesDir, "saver/copied")
    private val decoder = SaverImageDecoder(app, SaverImageDecoder.InputSource.Picker)
    private companion object { val lane = Mutex() }

    private fun dir(source: PickedPhotoSource) = File(root, source.directory)
    private fun file(source: PickedPhotoSource, id: UUID) = File(dir(source), "$id.webp")
    private fun records(): List<CopiedPhoto> = PickedPhotoSource.entries.flatMap { source ->
        val directory = dir(source)
        val files = if (!directory.exists()) emptyArray() else directory.listFiles()
            ?: throw IOException("Unreadable photo library")
        files.mapNotNull { entry ->
            if (!entry.isFile || !entry.name.endsWith(".webp")) return@mapNotNull null
            val id = runCatching { UUID.fromString(entry.nameWithoutExtension) }.getOrNull() ?: return@mapNotNull null
            if (entry.name != "$id.webp") return@mapNotNull null
            CopiedPhoto(source, id, entry.lastModified(), entry.length())
        }
    }.sortedWith(compareByDescending<CopiedPhoto> { it.addedAtMs }.thenBy { it.id })

    suspend fun list(): List<CopiedPhoto> = withContext(Dispatchers.IO) {
        lane.withLock { records() }
    }

    /** Import while the picker grant is available. Each completed file is an
     *  independent durable import; cancelling a batch leaves those files intact.
     *  Decode and re-encode off the UI thread; never retain an input stream or
     *  ask for a persistent picker grant. No eviction on reaching the caps.
     */
    suspend fun add(
        source: PickedPhotoSource, uris: List<Uri>, screenLongEdge: Int,
        progress: (PhotoImportResult) -> Unit = {},
    ): PhotoImportResult = withContext(Dispatchers.IO) {
        lane.withLock {
            var result = PhotoImportResult()
            val existing = try {
                // A killed prior writer may leave a temp file, but there is no
                // committed index entry for it. Only clear SafeFile's private
                // temporary/copy files in these dedicated directories.
                for (group in PickedPhotoSource.entries) {
                    if (SafeFile.eraseCopiesIn(dir(group)).isNotEmpty()) throw IOException("Could not clear photo staging files")
                }
                records()
            } catch (_: IOException) {
                return@withLock PhotoImportResult(writeFailed = uris.size).also(progress)
            }
            var count = existing.size
            var bytes = existing.sumOf { it.bytes }
            for ((index, uri) in uris.withIndex()) {
                currentCoroutineContext().ensureActive()
                if (count >= COPIED_PHOTO_CAP || bytes >= COPIED_PHOTO_BYTES) {
                    result = result.copy(overLimit = result.overLimit + uris.size - index)
                    progress(result)
                    break
                }
                // Only the picker-supplied content URI is ever read. No file
                // path, external write, network client or original deletion.
                val encoded = try {
                    if (uri.scheme != "content") null else encode(uri, screenLongEdge)
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    null
                }
                if (encoded == null) {
                    result = result.copy(unreadable = result.unreadable + 1)
                    progress(result)
                    continue
                }
                if (encoded.size > COPIED_PHOTO_BYTES - bytes) {
                    result = result.copy(overLimit = result.overLimit + 1)
                    progress(result)
                    continue
                }
                currentCoroutineContext().ensureActive()
                try {
                    val id = UUID.randomUUID()
                    SafeFile.writeBytes(file(source, id), encoded)
                    count++
                    bytes += encoded.size
                    result = result.copy(added = result.added + 1)
                } catch (_: IOException) {
                    result = result.copy(writeFailed = result.writeFailed + 1)
                }
                progress(result)
            }
            result
        }
    }

    private suspend fun encode(uri: Uri, edge: Int): ByteArray? {
        val bitmap = decoder.uri(uri, edge)
        try {
            val out = ByteArrayOutputStream()
            // Re-encoding the decoded pixels drops EXIF/GPS and other original
            // metadata. ImageDecoder applies the original orientation first.
            return if (bitmap.compress(Bitmap.CompressFormat.WEBP_LOSSY, 85, out)) out.toByteArray() else null
        } finally {
            bitmap.recycle()
        }
    }

    suspend fun bitmap(photo: CopiedPhoto, screenLongEdge: Int): Bitmap? = withContext(Dispatchers.IO) {
        lane.withLock {
            try {
                val entry = file(photo.source, photo.id)
                if (!entry.isFile) null else decodeSaverFile(entry, screenLongEdge)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                null
            }
        }
    }

    /** Called only by a management UI that explicitly removes Crema copies. */
    suspend fun remove(photo: CopiedPhoto): Boolean = remove(setOf(photo)) == 1

    suspend fun remove(photos: Set<CopiedPhoto>): Int = withContext(Dispatchers.IO) {
        lane.withLock {
            var removed = 0
            for (photo in photos) {
                currentCoroutineContext().ensureActive()
                if (SafeFile.erase(file(photo.source, photo.id))) removed++
            }
            removed
        }
    }

    /** Erase only this feature's dedicated private directories. */
    suspend fun clear(): Boolean = withContext(Dispatchers.IO) {
        lane.withLock {
            val outcomes = PickedPhotoSource.entries.map { source ->
                val directory = dir(source)
                !directory.exists() || directory.deleteRecursively()
            }
            val inputCleared = decoder.clear()
            outcomes.all { it } && inputCleared
        }
    }

}
