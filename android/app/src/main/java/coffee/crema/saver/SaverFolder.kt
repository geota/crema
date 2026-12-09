package coffee.crema.saver

import android.content.Context
import android.database.ContentObserver
import android.database.Cursor
import android.graphics.Bitmap
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File
import java.security.MessageDigest
import java.util.PriorityQueue
import kotlin.math.roundToInt

/** A local folder photo, never part of a backup or a relay payload. */
internal data class FolderPhoto(
    val tree: Uri,
    val documentId: String,
    val modifiedAtMs: Long,
) : SaverPhoto {
    override val photoTime get() = modifiedAtMs
    val uri: Uri get() = DocumentsContract.buildDocumentUriUsingTree(tree, documentId)
    // A replacement in place is a new image. Neither a provider's name nor its
    // raw document id is used as a disk path.
    fun cacheKey(edge: Int): String = MessageDigest.getInstance("SHA-256")
        .digest("$tree\u0000$documentId\u0000$modifiedAtMs\u0000$edge".toByteArray(Charsets.UTF_8))
        .joinToString("") { "%02x".format(it) }
}

internal sealed interface FolderListing {
    data object NotChosen : FolderListing
    data object Missing : FolderListing
    data class Ready(val tree: Uri, val name: String, val photos: List<FolderPhoto>, val total: Int, val checkedAtMs: Long) : FolderListing
}

private val IMAGE_MIMES = setOf("image/jpeg", "image/png", "image/webp", "image/heic", "image/heif")
internal const val FOLDER_PHOTO_CAP = 500
internal const val SAVER_CACHE_BYTES = 150L * 1024 * 1024
private val newestFirst = compareByDescending<FolderPhoto> { it.modifiedAtMs }.thenBy { it.documentId }

/** Read only the top-level image rows. Keep at most the newest 500 in memory,
 *  even for a large camera folder. The count includes the older photos. */
internal suspend fun folderPhotos(tree: Uri, cursor: Cursor): Pair<List<FolderPhoto>, Int> {
    val id = cursor.getColumnIndexOrThrow(Document.COLUMN_DOCUMENT_ID)
    val mime = cursor.getColumnIndexOrThrow(Document.COLUMN_MIME_TYPE)
    val modified = cursor.getColumnIndex(Document.COLUMN_LAST_MODIFIED)
    val kept = PriorityQueue(FOLDER_PHOTO_CAP, newestFirst.reversed())
    var total = 0
    while (cursor.moveToNext()) {
        currentCoroutineContext().ensureActive()
        if (cursor.getString(mime) !in IMAGE_MIMES) continue
        val docId = cursor.getString(id) ?: continue
        total++
        val photo = FolderPhoto(tree, docId, if (modified < 0 || cursor.isNull(modified)) 0 else cursor.getLong(modified))
        if (kept.size < FOLDER_PHOTO_CAP) kept.add(photo)
        else if (newestFirst.compare(photo, kept.peek()) < 0) {
            kept.remove()
            kept.add(photo)
        }
    }
    return kept.sortedWith(newestFirst) to total
}

/** No upscaling, and never decode the long edge beyond the screen or 2560px. */
internal fun saverImageSize(width: Int, height: Int, screenLongEdge: Int): Pair<Int, Int> {
    val edge = screenLongEdge.coerceIn(1, 2560)
    val scale = (edge.toDouble() / maxOf(width, height).coerceAtLeast(1)).coerceAtMost(1.0)
    return (width * scale).roundToInt().coerceAtLeast(1) to (height * scale).roundToInt().coerceAtLeast(1)
}

/** Evict only our derived cache files, oldest access first; never source photos. */
internal fun trimSaverCache(dir: File, cap: Long = SAVER_CACHE_BYTES) {
    val entries = dir.listFiles { f -> f.isFile && f.name.endsWith(".webp") }.orEmpty().sortedBy { it.lastModified() }
    var bytes = entries.sumOf { it.length() }
    for (file in entries) {
        if (bytes <= cap) break
        val size = file.length()
        if (file.delete()) bytes -= size
    }
}

/** SAF folder grant + downscaled cache (D1/D7). All writes are private copies;
 *  the selected document tree is read-only. No backup/relay/settings wire data.
 *  All instances share a lane so a folder switch or erase cannot race a cache
 *  write. Provider failures are ordinary unavailable photos, not app failures. */
internal class SaverFolder(context: Context, access: FolderGrantAccess = ResolverFolderGrants(context.applicationContext.contentResolver)) {
    private val app = context.applicationContext
    private val resolver = app.contentResolver
    private val grants = SaverFolderGrants(File(app.noBackupFilesDir, "saver/folder.json"), access)
    private val decoder = SaverImageDecoder(app, SaverImageDecoder.InputSource.Folder)
    private val cache = File(app.cacheDir, "saver/folder")
    private companion object { val lane = Mutex() }

    private fun chosen(): Uri? = grants.selected()
    private fun authorized(tree: Uri): Boolean = runCatching { grants.authorized(tree) }.getOrDefault(false)

    /** Revocation does not reliably trigger a document notification. Cheap
     *  exact-grant polling is independent of listing, decoding and rotation;
     *  it deliberately does not wait on the folder lane or a slow provider. */
    fun authorization(): Flow<Uri?> = flow {
        while (true) {
            emit(runCatching { chosen()?.takeIf(::authorized) }.getOrNull())
            delay(2_000)
        }
    }.distinctUntilChanged().flowOn(Dispatchers.IO)

    private fun folderName(tree: Uri): String? {
        val root = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
        return resolver.query(root, arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
    }

    suspend fun choose(uri: Uri): Boolean = withContext(Dispatchers.IO) {
        lane.withLock {
            val old = runCatching { chosen() }.getOrNull()
            val ok = grants.choose(uri) { folderName(uri) != null }
            if (ok && old != uri) cache.deleteRecursively()
            ok
        }
    }

    /** Invalidate selection first; retain exact failed-revocation receipts
     *  for later erase/load. Clean derived and transient bytes even on a
     *  grant failure; never touch the original documents. */
    suspend fun clear(): Boolean = withContext(Dispatchers.IO) {
        lane.withLock {
            val grantCleared = runCatching { grants.clear() }.getOrDefault(false)
            val cacheCleared = !cache.exists() || cache.deleteRecursively()
            val inputCleared = decoder.clear()
            grantCleared && cacheCleared && inputCleared
        }
    }

    suspend fun list(): FolderListing = withContext(Dispatchers.IO) {
        lane.withLock {
            try {
                runCatching { grants.reconcile() }
                val tree = chosen() ?: return@withLock FolderListing.NotChosen
                if (!authorized(tree)) {
                    cache.deleteRecursively()
                    return@withLock FolderListing.Missing
                }
                val rootId = DocumentsContract.getTreeDocumentId(tree)
                val name = folderName(tree) ?: return@withLock FolderListing.Missing
                val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, rootId)
                val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_MIME_TYPE, Document.COLUMN_LAST_MODIFIED)
                val (photos, total) = resolver.query(children, columns, null, null, null)?.use { folderPhotos(tree, it) }
                    ?: return@withLock FolderListing.Missing
                FolderListing.Ready(tree, name, photos, total, System.currentTimeMillis())
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                FolderListing.Missing
            }
        }
    }

    /** Only collected while the saver is visible. Re-list on provider change
     *  or every 15 minutes, including when a provider is temporarily missing.
     *  Unregister on cancellation; a notification triggers reading, not a
     *  change to the idle/sleep/machine clocks. */
    fun listings(): Flow<FolderListing> = flow {
        val changed = Channel<Unit>(Channel.CONFLATED)
        val observer = object : ContentObserver(null) {
            override fun onChange(selfChange: Boolean) { changed.trySend(Unit) }
        }
        var watched: Uri? = null
        try {
            while (true) {
                val tree = lane.withLock { runCatching { chosen() }.getOrNull() }
                if (tree != watched) {
                    if (watched != null) resolver.unregisterContentObserver(observer)
                    watched = null
                    if (tree != null) {
                        // Not every provider implements notifications. Polling is
                        // the fallback, not a reason to reject a readable folder.
                        runCatching {
                            val children = DocumentsContract.buildChildDocumentsUriUsingTree(
                                tree, DocumentsContract.getTreeDocumentId(tree),
                            )
                            resolver.registerContentObserver(children, true, observer)
                            watched = tree
                        }
                    }
                }
                emit(list())
                withTimeoutOrNull(15 * 60_000L) { changed.receive() }
            }
        } finally {
            if (watched != null) runCatching { resolver.unregisterContentObserver(observer) }
            changed.close()
        }
    }.flowOn(Dispatchers.IO)

    /** At show time, decode to screen size (ImageDecoder honours EXIF rotation).
     *  Unknown last-modified dates are not cached: we could not tell a replaced
     *  document from the old one. A stale selection cannot add cache files. */
    suspend fun bitmap(photo: FolderPhoto, screenLongEdge: Int): Bitmap? = withContext(Dispatchers.IO) {
        lane.withLock {
            try {
                if (!authorized(photo.tree)) return@withLock null
                val edge = screenLongEdge.coerceIn(1, 2560)
                val file = File(cache, photo.cacheKey(edge) + ".webp")
                if (photo.modifiedAtMs > 0 && file.isFile) {
                    val decoded = runCatching { decodeSaverFile(file, edge) }.getOrNull()
                    if (decoded != null) {
                        if (!authorized(photo.tree)) { file.delete(); decoded.recycle(); return@withLock null }
                        file.setLastModified(System.currentTimeMillis())
                        return@withLock decoded
                    }
                    file.delete()
                }
                val bitmap = decoder.uri(photo.uri, edge)
                currentCoroutineContext().ensureActive()
                if (!authorized(photo.tree)) { bitmap.recycle(); return@withLock null }
                if (photo.modifiedAtMs > 0) {
                    // A cache write failure doesn't hide a photo we can still display.
                    runCatching {
                        val bytes = ByteArrayOutputStream()
                        if (bitmap.compress(Bitmap.CompressFormat.WEBP_LOSSY, 85, bytes)) {
                            SafeFile.writeBytes(file, bytes.toByteArray())
                            trimSaverCache(cache)
                        }
                    }
                }
                if (!authorized(photo.tree)) { file.delete(); bitmap.recycle(); return@withLock null }
                bitmap
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                null
            }
        }
    }

}
