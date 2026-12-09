package coffee.crema.saver

import android.app.Application
import android.net.Uri
import coffee.crema.persist.SafeFile
import kotlinx.serialization.json.Json
import kotlinx.coroutines.test.runTest
import org.robolectric.RuntimeEnvironment
import java.io.File
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.IOException
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SaverFolderGrantsTest {
    @get:Rule val files = TemporaryFolder()
    private val old = Uri.parse("content://test.documents/tree/old")
    private val next = Uri.parse("content://test.documents/tree/next")
    private val unrelated = Uri.parse("content://test.documents/tree/unrelated")

    private class Grants(vararg initial: Uri) : FolderGrantAccess {
        val held = initial.toMutableSet()
        val acquired = mutableListOf<Uri>()
        val revoked = mutableListOf<Uri>()
        val failRelease = mutableSetOf<Uri>()
        override fun hasRead(uri: Uri) = uri in held
        override fun takeRead(uri: Uri) { acquired += uri; held += uri }
        override fun releaseRead(uri: Uri) {
            if (uri in failRelease) throw SecurityException("temporary refusal")
            revoked += uri; held -= uri
        }
    }

    @Test fun `pre-existing exact read grant remains after choose switch and clear`() = runTest {
        val access = Grants(old, unrelated)
        val receipt = SaverFolderGrants(files.root.resolve("folder.json"), access)
        assertTrue(receipt.choose(old) { true })
        assertTrue(receipt.read().ownedRead.isEmpty())
        assertTrue(receipt.choose(next) { true })
        assertEquals(setOf(next.toString()), receipt.read().ownedRead)
        assertTrue(receipt.clear())
        assertEquals(setOf(old, unrelated), access.held)
        assertEquals(listOf(next), access.acquired)
        assertEquals(listOf(next), access.revoked)
    }

    @Test fun `failed old release and failed erase retain only exact pending grants for retry`() = runTest {
        val access = Grants(unrelated)
        val file = files.root.resolve("folder.json")
        val receipt = SaverFolderGrants(file, access)
        assertTrue(receipt.choose(old) { true })
        access.failRelease += old
        assertTrue(receipt.choose(next) { true })
        assertEquals(next, receipt.selected())
        assertEquals(setOf(old.toString(), next.toString()), receipt.read().ownedRead)
        access.failRelease += next
        assertFalse(receipt.clear())
        assertNull(receipt.selected())
        assertFalse(receipt.authorized(next))
        assertTrue(file.isFile)
        // A later process/load can finish the exact cleanup, but not anything
        // else in the OS's permission list.
        access.failRelease.clear()
        assertTrue(SaverFolderGrants(file, access).clear())
        assertFalse(file.exists())
        assertEquals(setOf(unrelated), access.held)
        assertEquals(setOf(old, next), access.revoked.toSet())
    }

    @Test fun `interrupted acquisition receipt is reconciled without losing selected grant`() = runTest {
        val access = Grants(old, next, unrelated)
        val file = files.root.resolve("folder.json")
        file.writeText(Json.encodeToString(SaverGrantReceipt(old.toString(), setOf(old.toString(), next.toString()))))
        val receipt = SaverFolderGrants(file, access)
        assertTrue(receipt.reconcile())
        assertEquals(old, receipt.selected())
        assertEquals(setOf(old, unrelated), access.held)
        assertEquals(listOf(next), access.revoked)
    }

    @Test fun `failed durable selection keeps old folder and releases only newly owned grant`() = runTest {
        val access = Grants(unrelated)
        val file = files.root.resolve("folder.json")
        val receipt = SaverFolderGrants(file, access)
        assertTrue(receipt.choose(old) { true })
        var writes = 0
        SafeFile.beforeRename = { tmp ->
            if (tmp.parentFile == file.parentFile && ++writes == 2) throw IOException("disk write failed (test)")
        }
        try {
            assertFalse(receipt.choose(next) { true })
            assertEquals(old, receipt.selected())
            assertEquals(setOf(old, unrelated), access.held)
            assertEquals(setOf(old.toString()), receipt.read().ownedRead)
        } finally { SafeFile.beforeRename = {} }
    }

    @Test fun `ownership receipt is durable before acquiring read grant`() = runTest {
        val access = Grants(unrelated)
        val receipt = SaverFolderGrants(files.root.resolve("folder.json"), access)
        SafeFile.beforeRename = { throw IOException("disk write failed (test)") }
        try {
            assertFalse(receipt.choose(next) { true })
            assertTrue(access.acquired.isEmpty())
            assertEquals(setOf(unrelated), access.held)
            assertNull(receipt.selected())
        } finally { SafeFile.beforeRename = {} }
    }

    @Test fun `folder erase clears bytes but preserves failed grant receipt for another attempt`() = runTest {
        val app = RuntimeEnvironment.getApplication()
        val access = Grants(old, unrelated)
        access.failRelease += old
        val file = File(app.noBackupFilesDir, "saver/folder.json").apply {
            parentFile!!.mkdirs()
            writeText(Json.encodeToString(SaverGrantReceipt(old.toString(), setOf(old.toString()))))
        }
        val cache = File(app.cacheDir, "saver/folder/photo.webp").apply { parentFile!!.mkdirs(); writeText("derived") }
        val temporary = File(app.cacheDir, "saver/folder-input/photo-stale.input").apply { parentFile!!.mkdirs(); writeText("staged") }
        val folder = SaverFolder(app, access)
        assertFalse(folder.clear())
        assertTrue(file.isFile)
        assertFalse(cache.exists())
        assertFalse(temporary.exists())
        assertEquals(FolderListing.NotChosen, folder.list())
        access.failRelease.clear()
        assertTrue(folder.clear())
        assertFalse(file.exists())
        assertEquals(setOf(unrelated), access.held)
    }

}
