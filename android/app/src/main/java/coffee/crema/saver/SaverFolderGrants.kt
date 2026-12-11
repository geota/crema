package coffee.crema.saver

import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File
import java.io.IOException

/** Android's persistent grant is app-wide, not an ownership handle. Record
 *  only exact read grants that were absent before this feature acquired them.
 *  A pre-existing read grant (even for our chosen tree) belongs to its prior
 *  owner. Never enumerate-and-release all persisted permissions. All saver
 *  acquisition and release calls are serialized by SaverFolder's lane.
 */
internal interface FolderGrantAccess {
    fun hasRead(uri: Uri): Boolean
    fun takeRead(uri: Uri)
    fun releaseRead(uri: Uri)
}

internal class ResolverFolderGrants(private val resolver: ContentResolver) : FolderGrantAccess {
    override fun hasRead(uri: Uri) = resolver.persistedUriPermissions.any { it.uri == uri && it.isReadPermission }
    override fun takeRead(uri: Uri) = resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
    override fun releaseRead(uri: Uri) = resolver.releasePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
}

@Serializable
internal data class SaverGrantReceipt(val selected: String? = null, val ownedRead: Set<String> = emptySet())

internal fun isSaverTree(uri: Uri): Boolean = uri.scheme == "content" && DocumentsContract.isTreeUri(uri)

/** A tiny durable receipt, also the sole selected-folder pointer. The write
 *  ahead of acquisition covers a killed process between take and selection;
 *  the write ahead of release covers a killed process between switching or
 *  clearing and revoking. If release or its receipt rewrite fails, keep the
 *  exact pending entries for reconciliation on the next load/clear. Android
 *  currently has no other Crema tree-grant acquirer; any future acquirer of
 *  the same exact read grant must use a common ownership ledger instead.
 */
// folder.uri was a development-only marker in the initial #830 branch;
// no shipped build had it. Do not infer ownership from an old marker or
// from Android's entire app-wide permission list.
internal class SaverFolderGrants(private val file: File, private val access: FolderGrantAccess) {
    fun read(): SaverGrantReceipt {
        if (!file.exists()) return SaverGrantReceipt()
        val receipt = Json.decodeFromString<SaverGrantReceipt>(file.readText())
        if ((receipt.ownedRead + listOfNotNull(receipt.selected)).any { !isSaverTree(Uri.parse(it)) }) {
            throw IOException("Invalid saver folder receipt")
        }
        return receipt
    }

    fun selected(): Uri? = read().selected?.let(Uri::parse)
    fun authorized(tree: Uri): Boolean = selected() == tree && access.hasRead(tree)

    private fun save(receipt: SaverGrantReceipt) {
        if (receipt.selected == null && receipt.ownedRead.isEmpty()) {
            if (!SafeFile.erase(file)) throw IOException("Couldn't clear saver folder receipt")
        } else SafeFile.write(file, Json.encodeToString(receipt), keepBackup = false)
    }

    /** A failure is not a successful erase: the durable receipt remains so a
     *  later clear or load can retry only grants acquired by this feature. */
    fun reconcile(): Boolean {
        val receipt = read()
        val remaining = receipt.ownedRead.filterTo(mutableSetOf()) { text ->
            if (text == receipt.selected) true
            else {
                val uri = Uri.parse(text)
                !runCatching {
                    if (access.hasRead(uri)) access.releaseRead(uri)
                    !access.hasRead(uri)
                }.getOrDefault(false)
            }
        }
        if (remaining != receipt.ownedRead) save(receipt.copy(ownedRead = remaining))
        else if (receipt.selected == null && remaining.isEmpty() && file.exists()) save(receipt)
        return remaining.all { it == receipt.selected }
    }

    suspend fun choose(uri: Uri, readable: suspend () -> Boolean): Boolean {
        if (!isSaverTree(uri)) return false
        val text = uri.toString()
        try {
            // Retry stale abandoned grants before a new operation. Failure to
            // release does not discard the retained ownership entry.
            reconcile()
            var receipt = read()
            if (!access.hasRead(uri)) {
                if (text !in receipt.ownedRead) {
                    receipt = receipt.copy(ownedRead = receipt.ownedRead + text)
                    save(receipt) // Before granting, not after.
                }
                access.takeRead(uri)
                if (!access.hasRead(uri)) throw IOException("Read grant not persisted")
            }
            if (!readable()) throw IOException("Folder unavailable")
            currentCoroutineContext().ensureActive()
            // Until this is durable, the old selection and its grant remain.
            save(receipt.copy(selected = text))
        } catch (e: CancellationException) {
            runCatching { reconcile() }
            throw e
        } catch (_: Exception) {
            runCatching { reconcile() }
            return false
        }
        // The new selection is durable even if releasing an old owned grant
        // must be retried later. Pre-existing/borrowed grants are not touched.
        runCatching { reconcile() }
        return true
    }

    fun clear(): Boolean {
        val receipt = read()
        // First disallow every displayed frame, then reconcile owned grants.
        save(receipt.copy(selected = null))
        return reconcile()
    }
}
