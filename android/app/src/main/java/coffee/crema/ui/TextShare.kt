package coffee.crema.ui

import android.content.Context
import android.content.Intent
import androidx.core.content.FileProvider
import java.io.File

/*
 * The share sheet's two ways out (#613, #604 guardrail).
 *
 * - [shareText]: short text a person reads — a link, a crash report, the
 *   diagnostics. It is the only place a share intent carries `EXTRA_TEXT`;
 *   `scripts/check-android-exports.sh` (CI) fails on `EXTRA_TEXT` anywhere else.
 * - [shareFile]: file content (a shot, a profile) goes as a file the receiver
 *   reads through a content Uri, never as intent text: an intent's extras
 *   cross a Binder transaction, which fails past about 1 MB.
 */

/** Share [text] through the system share sheet. Only for short, human-readable text. */
fun shareText(context: Context, text: String, subject: String, chooserTitle: String) {
    val send = Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_SUBJECT, subject)
        putExtra(Intent.EXTRA_TEXT, text)
    }
    context.startActivity(Intent.createChooser(send, chooserTitle).newTaskIfNeeded(context))
}

/**
 * Share [bytes] as a file named [name] ([mime]) through the system share
 * sheet: written to its own folder under `cacheDir/share/` and handed over by
 * a read-only content Uri. Returns false when the file couldn't be written or
 * nothing could take it.
 */
fun shareFile(context: Context, name: String, mime: String, bytes: ByteArray, chooserTitle: String): Boolean {
    return runCatching {
        val share = File(context.cacheDir, SHARE_DIR).apply { mkdirs() }
        pruneShared(share, System.currentTimeMillis())
        // Its own folder, so a later share of the same name never writes over
        // a file a receiving app may still be reading (#704).
        val dir = File(share, java.util.UUID.randomUUID().toString()).apply { mkdirs() }
        val file = File(dir, name.replace(Regex("[^A-Za-z0-9._-]"), "_"))
        file.writeBytes(bytes)
        val uri = FileProvider.getUriForFile(context, "${coffee.crema.BuildConfig.APPLICATION_ID}.fileprovider", file)
        val send = Intent(Intent.ACTION_SEND).apply {
            type = mime
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_TITLE, name)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        context.startActivity(
            Intent.createChooser(send, chooserTitle)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                .newTaskIfNeeded(context),
        )
        true
    }.getOrDefault(false)
}

/** An app (not activity) context can only start an activity in a new task. */
private fun Intent.newTaskIfNeeded(context: Context): Intent =
    if (context is android.app.Activity) this else addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

/** Under `cacheDir`: what [shareFile] hands over. */
private const val SHARE_DIR = "share"

/** Under `cacheDir`: the damaged store files the user shared ([MainViewModel.shareKeptAside]). */
internal const val KEPT_ASIDE_DIR = "kept-aside"

/**
 * Erase all data's share of the cache ([coffee.crema.persist.Eraser.TEMP_FILES]):
 * the shared copies, and what a killed app left of a backup or an import. A
 * backup still being saved goes when that is done. What it couldn't delete.
 */
internal fun eraseTempFiles(cache: File): List<String> {
    // Whatever date the file has.
    sweepBackupTemp(cache, keepMs = Long.MIN_VALUE)
    val imports = cache.listFiles { f -> f.isFile && f.name.startsWith(coffee.crema.beans.ARCHIVE_TEMP_PREFIX) }.orEmpty()
    return (listOf(File(cache, SHARE_DIR), File(cache, KEPT_ASIDE_DIR)) + imports)
        .filterNot { coffee.crema.restore.deleteTree(it) }.map { it.name }
}

/** How long a shared file stays for the app that took it: long enough to read it. */
internal const val SHARED_FILE_KEEP_MS = 60L * 60 * 1000

/**
 * Remove what earlier shares left in [share] once it's older than
 * [SHARED_FILE_KEEP_MS] (#704): never the file a receiving app may still be
 * reading, as removing every earlier share did.
 */
internal fun pruneShared(share: File, nowMs: Long) {
    share.listFiles()?.forEach { f ->
        if (nowMs - f.lastModified() > SHARED_FILE_KEEP_MS) f.deleteRecursively()
    }
}
