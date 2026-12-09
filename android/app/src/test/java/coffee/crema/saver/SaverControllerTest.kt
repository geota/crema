package coffee.crema.saver

import android.app.Application
import android.net.Uri
import coffee.crema.persist.SafeFile
import coffee.crema.persist.StoreLock
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withContext
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.io.File
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class SaverControllerTest {
    @Test fun `appearance is device-local, persists, and does not need a machine session`() = runTest {
        val app = RuntimeEnvironment.getApplication()
        val controller = SaverController(app, this) { error(it) }
        controller.state.first { it.ready && !it.busy }
        assertEquals(SaverPrefs(), controller.state.value.prefs)
        controller.update { it.copy(background = SaverBackground.Photos, deviceOn = false, everySeconds = 10, nightStart = 21 * 60 + 15) }
        val changed = controller.state.first { !it.busy }.prefs
        assertEquals(SaverBackground.Photos, changed.background)
        assertFalse(changed.deviceOn)
        val file = File(app.noBackupFilesDir, "saver/appearance.json")
        assertTrue(file.isFile)
        assertFalse(File(app.filesDir, "saver/appearance.json").exists())
        val restarted = SaverController(app, this) { error(it) }
        assertEquals(changed, restarted.state.first { it.ready && !it.busy }.prefs)
    }

    @Test fun `library startup clears abandoned staging without decoding a photo`() = runTest {
        val app = RuntimeEnvironment.getApplication()
        val stale = listOf("folder-input", "picker-input", "folder").map { dir ->
            File(app.cacheDir, "saver/$dir/" + if (dir == "folder") "photo.webp" else "photo-stale.input").apply {
                parentFile!!.mkdirs()
                writeText("synthetic abandoned bytes")
            }
        }
        val controller = SaverController(app, this) { error(it) }
        controller.state.first { it.ready && !it.busy }
        assertTrue(stale.none { it.exists() })
    }

    @Test fun `erase fences pending picker results and an in-flight atomic settings write`() = runTest {
        val app = RuntimeEnvironment.getApplication()
        val notices = mutableListOf<String>()
        val controller = SaverController(app, this) { notices += it }
        controller.state.first { it.ready && !it.busy }
        val stalePicker = assertNotNull(controller.pickerToken())
        val file = File(app.noBackupFilesDir, "saver/appearance.json")
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        SafeFile.beforeRename = { tmp ->
            if (tmp.name.startsWith("appearance.json")) {
                entered.countDown()
                check(release.await(10, TimeUnit.SECONDS))
            }
        }
        try {
            controller.update { it.copy(background = SaverBackground.Photos) }
            assertTrue(withContext(Dispatchers.IO) { entered.await(5, TimeUnit.SECONDS) })
            controller.beginErase()
            assertEquals(SaverBackground.Clock, controller.state.value.prefs.background)
            controller.add(stalePicker, PickedPhotoSource.Device, listOf(Uri.parse("content://test.photos/late")), 320)
            release.countDown()
            assertTrue(StoreLock.mutex.withLock { controller.eraseLocked() }.isEmpty())
            assertFalse(file.exists())
            controller.add(stalePicker, PickedPhotoSource.GooglePhotos, listOf(Uri.parse("content://test.photos/late")), 320)
            assertFalse(controller.state.value.busy)
            assertTrue(controller.state.value.copies.isEmpty())
            assertTrue(notices.isEmpty())
        } finally {
            release.countDown()
            SafeFile.beforeRename = {}
        }
    }

    @Test fun `marks baseline on load and retains only current members across refresh and acknowledgement`() {
        val tree = Uri.parse("content://test.documents/tree/folder")
        val first = FolderPhoto(tree, "first", 1)
        val second = FolderPhoto(tree, "second", 2)
        fun listing(vararg photos: FolderPhoto) = FolderListing.Ready(tree, "Folder", photos.toList(), photos.size, 1)
        val device = CopiedPhoto(PickedPhotoSource.Device, UUID.randomUUID(), 10, 42)
        val baseline = SaverLibraryUi().refreshed(listing(first), listOf(device)).copy(ready = true)
        assertTrue(baseline.newPhotos.isEmpty())
        val changed = baseline.copy(unavailable = setOf(first, device)).refreshed(listing(first, second), listOf(device))
        assertEquals(setOf(second), changed.newPhotos)
        val acknowledged = changed.copy(newPhotos = emptySet()).refreshed(listing(first, second), listOf(device))
        assertTrue(acknowledged.newPhotos.isEmpty())
        val forgotten = acknowledged.refreshed(FolderListing.NotChosen, emptyList())
        assertTrue(forgotten.newPhotos.isEmpty())
        assertTrue(forgotten.unavailable.isEmpty())
    }

    @Test fun `mixed sources use newest first and independent selection toggles`() {
        val tree = Uri.parse("content://test.documents/tree/folder")
        val folder = FolderPhoto(tree, "doc", 15)
        val device = CopiedPhoto(PickedPhotoSource.Device, UUID.randomUUID(), 10, 42)
        val google = CopiedPhoto(PickedPhotoSource.GooglePhotos, UUID.randomUUID(), 20, 42)
        val copies = listOf(device, google)
        val all = SaverPrefs()
        assertEquals(listOf(google, folder, device), mixSaverPhotos(listOf(folder), copies, all))
        assertEquals(listOf(folder), mixSaverPhotos(listOf(folder), copies, all.copy(deviceOn = false, googleOn = false)))
        assertEquals(listOf(google), mixSaverPhotos(listOf(folder), copies, all.copy(folderOn = false, deviceOn = false)))
    }
}
