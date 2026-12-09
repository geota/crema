package coffee.crema.saver

import android.app.Application
import android.content.ContentProvider
import android.content.ContentValues
import android.content.pm.ProviderInfo
import android.database.Cursor
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.ParcelFileDescriptor
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowContentResolver
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.io.RandomAccessFile
import java.util.UUID
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class CopiedPhotoStoreTest {
    @get:Rule val temp = TemporaryFolder()
    private val app get() = RuntimeEnvironment.getApplication()
    private val root get() = File(app.noBackupFilesDir, "saver/copied")
    private val pickerUri = Uri.parse("content://test.photos/photo/sample")

    @Test fun `picker sources copy pixels locally at bounded size and delete only copies`() = runTest {
        val original = registerPicker()
        val input = original.readBytes()
        val store = CopiedPhotoStore(app)
        assertEquals(PhotoImportResult(added = 1), store.add(PickedPhotoSource.Device, listOf(pickerUri), 320))
        assertEquals(PhotoImportResult(added = 1), store.add(PickedPhotoSource.GooglePhotos, listOf(pickerUri), 320))
        val photos = CopiedPhotoStore(app).list()
        assertEquals(PickedPhotoSource.entries.toSet(), photos.map { it.source }.toSet())
        for (photo in photos) {
            val file = File(root, "${photo.source.directory}/${photo.id}.webp")
            assertTrue(file.isFile)
            assertEquals("RIFF", file.inputStream().use { String(it.readNBytes(4)) })
            val decoded = assertNotNull(store.bitmap(photo, 320))
            assertEquals(320, decoded.width)
            assertEquals(240, decoded.height)
            decoded.recycle()
        }
        assertFalse(File(app.filesDir, "saver/copied").exists())
        assertTrue(app.contentResolver.persistedUriPermissions.isEmpty())
        assertTrue(File(app.cacheDir, "saver/picker-input").listFiles().isNullOrEmpty())
        assertTrue(store.remove(photos.first()))
        assertEquals(listOf(photos.last()), store.list())
        val other = File(app.noBackupFilesDir, "saver/unrelated").apply { writeText("keep") }
        assertTrue(store.clear())
        assertTrue(store.list().isEmpty())
        assertTrue(other.exists())
        assertContentEquals(input, original.readBytes())
    }

    @Test fun `batch progress counts every outcome and bulk removal leaves other copies and originals untouched`() = runTest {
        val original = registerPicker()
        val input = original.readBytes()
        val store = CopiedPhotoStore(app)
        val progress = mutableListOf<PhotoImportResult>()
        val result = store.add(PickedPhotoSource.Device, listOf(pickerUri, Uri.parse("file:///unavailable"), pickerUri), 320) { progress += it }
        assertEquals(listOf(1, 2, 3), progress.map { it.processed })
        assertEquals(PhotoImportResult(added = 2, unreadable = 1), result)
        assertEquals("Added 2 of 3 photos · 1 unreadable or too large", result.summary(3))
        store.add(PickedPhotoSource.GooglePhotos, listOf(pickerUri), 320)
        val photos = store.list()
        val selected = photos.filter { it.source == PickedPhotoSource.Device }.toSet()
        assertEquals(2, store.remove(selected))
        assertEquals(photos - selected, store.list())
        assertContentEquals(input, original.readBytes())
    }

    @Test fun `cancel batch reports durable successes and does not wait for remaining provider read`() = runTest {
        val original = registerPicker()
        val originalBytes = original.readBytes()
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        val reads = java.util.concurrent.atomic.AtomicInteger()
        val provider = SyntheticPicker(original) {
            if (reads.incrementAndGet() == 2) {
                entered.countDown()
                release.await(5, TimeUnit.SECONDS)
            }
        }
        provider.attachInfo(app, ProviderInfo().apply { authority = "test.photos" })
        ShadowContentResolver.registerProviderInternal("test.photos", provider)
        val controller = SaverController(app, this) { error(it) }
        controller.state.first { it.ready && !it.busy }
        try {
            controller.add(controller.pickerToken(), PickedPhotoSource.Device, List(3) { pickerUri }, 320)
            assertTrue(withContext(Dispatchers.IO) { entered.await(5, TimeUnit.SECONDS) })
            assertEquals(1, controller.state.value.copying?.result?.processed)
            controller.cancelImport()
            val state = controller.state.first { !it.busy }
            assertEquals(1, state.copies.size)
            assertEquals(state.copies.toSet(), state.newPhotos)
            assertEquals("Added 1 of 3 photos · 2 cancelled", state.completedCopy?.let { it.result.summary(it.total) })
            assertEquals(null, state.copying)
            controller.acknowledgeNew(state.photos())
            assertTrue(controller.state.value.newPhotos.isEmpty())
            assertContentEquals(originalBytes, original.readBytes())
        } finally { release.countDown() }
    }

    @Test fun `combined count cap never evicts an existing copy`() = runTest {
        for (i in 0 until COPIED_PHOTO_CAP) {
            val group = PickedPhotoSource.entries[i % 2]
            File(root, "${group.directory}/${UUID.randomUUID()}.webp").apply {
                parentFile!!.mkdirs()
                writeBytes(byteArrayOf(1))
            }
        }
        val store = CopiedPhotoStore(app)
        val before = store.list()
        assertEquals(PhotoImportResult(overLimit = 1), store.add(PickedPhotoSource.GooglePhotos, listOf(pickerUri), 320))
        assertEquals(before, store.list())
    }

    @Test fun `combined byte cap refuses a new photo without deleting old copies`() = runTest {
        val group = PickedPhotoSource.Device
        val existing = File(root, "${group.directory}/${UUID.randomUUID()}.webp").apply { parentFile!!.mkdirs() }
        RandomAccessFile(existing, "rw").use { it.setLength(COPIED_PHOTO_BYTES) }
        val store = CopiedPhotoStore(app)
        val before = store.list()
        assertEquals(PhotoImportResult(overLimit = 1), store.add(PickedPhotoSource.GooglePhotos, listOf(pickerUri), 320))
        assertEquals(before, store.list())
    }

    @Test fun `unreadable picker item leaves no private record`() = runTest {
        shadowOf(app.contentResolver).registerInputStream(pickerUri, ByteArrayInputStream(byteArrayOf(1, 2, 3)))
        val store = CopiedPhotoStore(app)
        assertEquals(PhotoImportResult(unreadable = 1), store.add(PickedPhotoSource.Device, listOf(pickerUri), 320))
        assertTrue(store.list().isEmpty())
        assertTrue(File(app.cacheDir, "saver/picker-input").listFiles().isNullOrEmpty())
    }

    @Test fun `failed atomic copy leaves no record and never modifies the original`() = runTest {
        val original = registerPicker()
        val input = original.readBytes()
        val store = CopiedPhotoStore(app)
        SafeFile.beforeRename = { staged ->
            if (staged.parentFile?.parentFile == root) throw IOException("no space (test)")
        }
        try {
            assertEquals(PhotoImportResult(writeFailed = 1), store.add(PickedPhotoSource.Device, listOf(pickerUri), 320))
            assertTrue(store.list().isEmpty())
            assertTrue(root.walkTopDown().none { it.isFile })
        } finally {
            SafeFile.beforeRename = {}
        }
        assertContentEquals(input, original.readBytes())
    }

    @Test fun `cancelled picker read cannot delay erase or recreate staging after clear`() = runTest {
        val original = registerPicker()
        val entered = CountDownLatch(1)
        val finish = CountDownLatch(1)
        val exited = CountDownLatch(1)
        val provider = SyntheticPicker(original) {
            entered.countDown()
            try {
                while (finish.count != 0L) {
                    try { finish.await(5, TimeUnit.SECONDS) }
                    catch (_: InterruptedException) { }
                }
            } finally { exited.countDown() }
        }
        provider.attachInfo(app, ProviderInfo().apply { authority = "test.photos" })
        ShadowContentResolver.registerProviderInternal("test.photos", provider)
        val store = CopiedPhotoStore(app)
        val staging = File(app.cacheDir, "saver/picker-input")
        val input = original.readBytes()
        try {
            val importing = async { store.add(PickedPhotoSource.Device, listOf(pickerUri), 320) }
            assertTrue(withContext(Dispatchers.IO) { entered.await(5, TimeUnit.SECONDS) })
            importing.cancelAndJoin()
            assertTrue(store.clear())
            assertTrue(exited.count == 1L)
            assertTrue(staging.listFiles().isNullOrEmpty())
            assertTrue(store.list().isEmpty())
        } finally {
            finish.countDown()
            assertTrue(withContext(Dispatchers.IO) { exited.await(5, TimeUnit.SECONDS) })
        }
        // Run a second ordinary read through the one worker to drain the
        // abandoned read, then check it didn't recreate durable paths.
        assertEquals(true, withContext(Dispatchers.IO) { SaverProviderRead.read { true } })
        assertTrue(staging.listFiles().isNullOrEmpty())
        assertTrue(store.list().isEmpty())
        assertContentEquals(input, original.readBytes())
    }

    private fun registerPicker(): File {
        val original = temp.newFile("sample.png")
        val source = Bitmap.createBitmap(800, 600, Bitmap.Config.ARGB_8888)
        source.eraseColor(Color.BLUE)
        original.outputStream().use { source.compress(Bitmap.CompressFormat.PNG, 100, it) }
        source.recycle()
        val provider = SyntheticPicker(original)
        provider.attachInfo(app, ProviderInfo().apply { authority = "test.photos" })
        ShadowContentResolver.registerProviderInternal("test.photos", provider)
        return original
    }

    private class SyntheticPicker(private val original: File, private val beforeOpen: () -> Unit = {}) : ContentProvider() {
        override fun onCreate() = true
        override fun getType(uri: Uri) = "image/png"
        override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
            if (mode != "r") throw FileNotFoundException("Read only")
            beforeOpen()
            return ParcelFileDescriptor.open(original, ParcelFileDescriptor.MODE_READ_ONLY)
        }
        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?): Cursor? = null
        override fun insert(uri: Uri, values: ContentValues?): Uri? = error("Read only")
        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int = error("Read only")
        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = error("Read only")
    }
}
