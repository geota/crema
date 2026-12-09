package coffee.crema.saver

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.net.Uri
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

// Allow ordinary large phone photos (including 50MP+), but don't let a
// provider stream or decoder header request unbounded work/memory. Both the
// streaming limit and original raster limit apply before the bitmap decode.
internal const val SAVER_INPUT_BYTES = 64L * 1024 * 1024
internal const val SAVER_ORIGINAL_EDGE = 32_768
internal const val SAVER_ORIGINAL_PIXELS = 100_000_000L

internal fun saverSourceDimensionsAllowed(width: Int, height: Int): Boolean =
    width in 1..SAVER_ORIGINAL_EDGE && height in 1..SAVER_ORIGINAL_EDGE &&
        width.toLong() * height.toLong() <= SAVER_ORIGINAL_PIXELS

/** Bound actual bytes read, not unreliable provider SIZE/length metadata. At
 *  most one extra byte detects an over-limit input; no excess byte is staged. */
internal fun stageSaverInput(input: InputStream, output: OutputStream, cap: Long = SAVER_INPUT_BYTES, check: () -> Unit = {}) {
    require(cap in 0..SAVER_INPUT_BYTES)
    val buffer = ByteArray(64 * 1024)
    var remaining = cap
    while (true) {
        check()
        val count = input.read(buffer, 0, minOf(buffer.size.toLong(), remaining + 1).toInt())
        if (count < 0) return
        if (count == 0) throw IOException("Photo stream did not progress")
        if (count > remaining) throw IOException("Photo exceeds encoded size limit")
        check()
        output.write(buffer, 0, count)
        remaining -= count
    }
}

/** One staged input across both source types; erased even on cancellation.
 *  Per-source dirs make an explicit source erase retry safe, and a leftover
 *  temporary file after process death is removed before another read. Input
 *  bytes (and their metadata) never enter durable photo storage or backups.
 */
internal class SaverImageDecoder(context: Context, source: InputSource) {
    internal enum class InputSource(val directory: String) { Folder("folder-input"), Picker("picker-input") }
    private val app = context.applicationContext
    private fun stagingFor(source: InputSource) = File(app.cacheDir, "saver/${source.directory}")
    private val staging = stagingFor(source)
    private companion object { val lane = Mutex() }

    suspend fun uri(uri: Uri, edge: Int): Bitmap = lane.withLock {
        // The shared lane also lets us sweep both source directories after
        // a killed process, so there can never be a second staged input.
        if (!InputSource.entries.map { clearStaging(stagingFor(it)) }.all { it }) throw IOException("Couldn't clear photo input staging")
        if (!staging.mkdirs() && !staging.isDirectory) throw IOException("Couldn't stage photo input")
        val tmp = File.createTempFile("photo-", ".input", staging)
        try {
            // The caller opens, closes and unlinks staging. A cancelled or
            // timed-out provider worker never has a pathname to reopen.
            tmp.outputStream().use { out ->
                val read = SaverProviderRead.read { signal ->
                    app.contentResolver.openAssetFileDescriptor(uri, "r", signal)?.use { asset ->
                        asset.createInputStream().use { input ->
                            stageSaverInput(input, out) { SaverProviderRead.check(signal) }
                        }
                        true
                    }
                }
                if (read != true) throw IOException("Photo unavailable or read timed out")
            }
            currentCoroutineContext().ensureActive()
            decodeSaverFile(tmp, edge)
        } finally {
            tmp.delete()
        }
    }

    suspend fun clear(): Boolean = lane.withLock { clearStaging(staging) }

    /** Opportunistic revoke cleanup must not wait for another source's read. */
    fun clearIfIdle(): Boolean {
        if (!lane.tryLock()) return false
        return try { clearStaging(staging) } finally { lane.unlock() }
    }

    /** At library load, sweep abandoned encoded inputs even when no photo is
     *  subsequently decoded. Never delete an active stage in another VM. */
    suspend fun cleanupAbandoned(): Boolean = lane.withLock {
        InputSource.entries.map { clearStaging(stagingFor(it)) }.all { it }
    }

    private fun clearStaging(staging: File): Boolean {
        if (!staging.exists()) return true
        val files = staging.listFiles() ?: return false
        // This directory contains only this decoder's generated temporaries.
        return files.map { it.isFile && it.name.startsWith("photo-") && it.name.endsWith(".input") && it.delete() }.all { it }
    }
}

/** Also apply size and raster bounds when reopening a private derivative. */
internal fun decodeSaverFile(file: File, edge: Int): Bitmap {
    if (!file.isFile || file.length() !in 1..SAVER_INPUT_BYTES) throw IOException("Photo exceeds encoded size limit or is missing")
    return ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
        if (!saverSourceDimensionsAllowed(info.size.width, info.size.height)) throw IOException("Photo dimensions exceed the supported limit")
        val (width, height) = saverImageSize(info.size.width, info.size.height, edge)
        decoder.setTargetSize(width, height)
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
    }
}
