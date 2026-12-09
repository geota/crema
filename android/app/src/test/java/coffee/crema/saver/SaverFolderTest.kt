package coffee.crema.saver

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.content.pm.ProviderInfo
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.provider.DocumentsContract.Document
import kotlinx.coroutines.test.runTest
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.rules.TemporaryFolder
import org.junit.Rule
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.shadows.ShadowContentResolver
import org.robolectric.annotation.Config
import android.app.Application
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SaverFolderTest {
    @get:Rule val files = TemporaryFolder()
    private val tree = Uri.parse("content://test.documents/tree/folder")

    @Test fun `only newest 500 images retained and non-images skipped`() = runTest {
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_MIME_TYPE, Document.COLUMN_LAST_MODIFIED)
        val cursor = MatrixCursor(columns)
        // Mixed order: the newest photo isn't at the head of the cursor.
        for (i in 0..519) cursor.addRow(arrayOf<Any>("p$i", "image/jpeg", i.toLong()))
        cursor.addRow(arrayOf<Any>("folder", Document.MIME_TYPE_DIR, 900L))
        cursor.addRow(arrayOf<Any>("notes", "text/plain", 901L))
        val (photos, total) = cursor.use { folderPhotos(tree, it) }
        assertEquals(520, total)
        assertEquals(500, photos.size)
        assertEquals("p519", photos.first().documentId)
        assertEquals("p20", photos.last().documentId)
    }

    @Test fun `image size preserves aspect ratio and never enlarges or exceeds the cap`() {
        assertEquals(1280 to 960, saverImageSize(8000, 6000, 1280))
        assertEquals(1920 to 2560, saverImageSize(6000, 8000, 4000))
        assertEquals(80 to 100, saverImageSize(80, 100, 1280))
    }

    @Test fun `cache key distinguishes updates sizes and folders`() {
        val photo = FolderPhoto(tree, "folder/photo", 1)
        val key = photo.cacheKey(1280)
        assertTrue(key.matches(Regex("[0-9a-f]{64}")))
        assertNotEquals(key, photo.copy(modifiedAtMs = 2).cacheKey(1280))
        assertNotEquals(key, photo.cacheKey(720))
        assertNotEquals(key, photo.copy(tree = Uri.parse("content://test.documents/tree/other")).cacheKey(1280))
    }

    @Test fun `cache eviction removes old derivatives only`() {
        val dir = files.newFolder("cache")
        val old = dir.resolve("old.webp").apply { writeBytes(ByteArray(4)); setLastModified(1000) }
        val recent = dir.resolve("recent.webp").apply { writeBytes(ByteArray(4)); setLastModified(2000) }
        val other = dir.resolve("other.txt").apply { writeText("unrelated") }
        trimSaverCache(dir, 4)
        assertTrue(!old.exists())
        assertTrue(recent.exists())
        assertTrue(other.exists())
    }

    @Test fun `folder grants persist locally, replace only after a readable selection, and clear only derived storage`() = runTest {
        val app = RuntimeEnvironment.getApplication()
        val provider = SyntheticFolderProvider()
        provider.attachInfo(app, ProviderInfo().apply { authority = "test.documents" })
        ShadowContentResolver.registerProviderInternal("test.documents", provider)
        val folder = SaverFolder(app)
        val other = Uri.parse("content://test.documents/tree/other")
        val missing = Uri.parse("content://test.documents/tree/missing")
        val unrelated = Uri.parse("content://unrelated.documents/tree/keep")
        app.contentResolver.takePersistableUriPermission(unrelated, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        assertEquals(FolderListing.NotChosen, folder.list())
        assertTrue(folder.choose(tree))
        assertFalse(folder.choose(missing))
        val initial = assertIs<FolderListing.Ready>(SaverFolder(app).list())
        assertEquals(tree, initial.tree)
        assertEquals(1, initial.photos.size)
        assertEquals(setOf(tree, unrelated), app.contentResolver.persistedUriPermissions.map { it.uri }.toSet())
        assertTrue(File(app.noBackupFilesDir, "saver/folder.json").isFile)
        assertFalse(File(app.filesDir, "saver/folder.json").exists())
        assertTrue(folder.choose(other))
        assertEquals(setOf(other, unrelated), app.contentResolver.persistedUriPermissions.map { it.uri }.toSet())
        val derivative = File(app.cacheDir, "saver/folder/test.webp").apply {
            parentFile!!.mkdirs()
            writeBytes(byteArrayOf(1))
        }
        app.contentResolver.releasePersistableUriPermission(other, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        assertEquals(FolderListing.Missing, folder.list())
        assertTrue(folder.clear())
        assertEquals(FolderListing.NotChosen, SaverFolder(app).list())
        assertFalse(derivative.exists())
        assertEquals(setOf(unrelated), app.contentResolver.persistedUriPermissions.map { it.uri }.toSet())
    }

    private class SyntheticFolderProvider : ContentProvider() {
        override fun onCreate() = true
        override fun getType(uri: Uri): String = Document.MIME_TYPE_DIR
        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?): Cursor? {
            if ("missing" in uri.pathSegments) return null
            return if (uri.lastPathSegment == "children") MatrixCursor(arrayOf(
                Document.COLUMN_DOCUMENT_ID, Document.COLUMN_MIME_TYPE, Document.COLUMN_LAST_MODIFIED,
            )).apply { addRow(arrayOf<Any>("sample-photo", "image/jpeg", 1L)) }
            else MatrixCursor(arrayOf(Document.COLUMN_DISPLAY_NAME)).apply { addRow(arrayOf("Synthetic folder")) }
        }
        override fun insert(uri: Uri, values: ContentValues?): Uri? = error("read-only provider")
        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int = error("read-only provider")
        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = error("read-only provider")
    }

}
