package coffee.crema.ui

import android.app.Application
import android.net.Uri
import androidx.core.content.FileProvider
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import coffee.crema.beans.BeanImageStore
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * The user's data outside the stores: what Crema puts in the app's cache, and
 * a restore's stage. Erase all data clears it, except what a restore still
 * holds, and a bag photo's camera original goes once the photo is stored.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class EraseCacheTest {
    private var store = ViewModelStore()
    private val app: Application get() = ApplicationProvider.getApplicationContext()
    private val stages get() = File(app.noBackupFilesDir, "restore-photos")
    private val fixtureZip = File("../../core/de1-domain/tests/fixtures/backup/android-zipoutputstream.crema.zip")

    /** FileProvider keeps each authority's folders for the process, and each test has folders of its own. */
    @Before fun forgetProviderFolders() {
        val folders = FileProvider::class.java.getDeclaredField("sCache").apply { isAccessible = true }.get(null) as MutableMap<*, *>
        synchronized(folders) { folders.clear() }
    }

    @After fun tearDown() = VmHarness.end(store)

    private fun vm(): MainViewModel = VmHarness.build(store).also { VmHarness.idle(); VmHarness.awaitStartupLoaded(it) }

    private fun plant(at: File) = at.apply { parentFile!!.mkdirs(); writeText("OLD-USER-DATA") }

    private fun erase(vm: MainViewModel) {
        VmHarness.awaitJob("the erase", vm.eraseAll())
        VmHarness.idle()
        assertTrue(MainViewModel.ERASED in vm.ui.value.userMessages, "everything erased: ${VmHarness.log(vm).filter { "Erase" in it }}")
    }

    @Test
    fun `Erase all data leaves nothing of the user's in the cache or a restore's stage`() {
        val vm = vm()
        val left = listOf(
            // A bag's camera photo, copies of damaged files, a shared shot.
            "bean-capture/bean_3aexample.jpg", "kept-aside/shots.json.corrupt-1700000000000", "share/some-id/shot.json",
            // What a killed app leaves: a backup being built, an archive being imported, a Drive download.
            "backup-tmp-1700000000000-abc.zip", "archive123.zip", "restore-drive-123.crema",
            // Where builds before #410 and #413 staged a restore.
            "restore-photos/bean_3aexample", "restore-picked.crema", "restore-drive.crema",
        ).map { plant(File(app.cacheDir, it)) } +
            listOf("incoming.crema", "photos/bean_3aexample").map { plant(File(stages, "stage-killed/$it")) }

        erase(vm)

        assertEquals(emptyList(), left.filter { it.exists() }.map { it.name }, "still on the device")
    }

    @Test
    fun `an erase leaves the stage of a restore still open`() {
        val vm = vm()
        vm.startRestoreFile(fixtureZip, "example", MainViewModel.RestoreMode.WIPE)
        VmHarness.idleUntil("the report") { vm.ui.value.restoreReport != null }
        val stage = stages.listFiles()!!.single()
        val killed = plant(File(stages, "stage-killed/incoming.crema"))

        erase(vm)

        assertTrue(!killed.exists(), "the leftover stage goes")
        assertTrue(stage.isDirectory, "the open report's stage stays")
        assertNotNull(vm.ui.value.restoreReport)
        val before = vm.ui.value.userMessages.size
        vm.confirmRestore()
        VmHarness.idleUntil("the restore", 60_000) { vm.ui.value.userMessages.size > before }
        assertTrue(BeanImageStore.exists(app, "bean:android-1"), "its photo came from the stage: ${vm.ui.value.userMessages.last()}")
    }

    /** An erase outlives its ViewModel (#760): the next one may pick a backup before it's done. */
    @Test
    fun `an erase leaves a stage made after it started`() {
        val vm = vm()
        val killed = plant(File(stages, "stage-killed/incoming.crema"))
        val reached = kotlinx.coroutines.CompletableDeferred<Unit>()
        val go = kotlinx.coroutines.CompletableDeferred<Unit>()
        vm.eraseHeldForTest = { reached.complete(Unit); go.await() }
        val job = vm.eraseAll()
        VmHarness.idleUntil("the erase, mid-way") { reached.isCompleted }
        val later = plant(File(stages, "stage-later/incoming.crema"))
        go.complete(Unit)
        VmHarness.awaitJob("the erase", job)
        assertTrue(!killed.exists(), "the leftover stage goes")
        assertTrue(later.exists(), "another ViewModel's stage stays")
    }

    private val photo = byteArrayOf(-1, -40, -1, 1, 2, 3)

    /** The camera writes [photo] to the Uri Crema hands it. */
    private fun shoot(vm: MainViewModel, beanId: String): Pair<Uri, File> {
        val uri = assertNotNull(vm.newCameraOutputUri(beanId))
        app.contentResolver.openOutputStream(uri)!!.use { it.write(photo) }
        return uri to File(app.cacheDir, "bean-capture").listFiles()!!.single()
    }

    @Test
    fun `the camera's original goes once the photo is stored`() {
        val vm = vm()
        val (uri, original) = shoot(vm, "bean:example")
        vm.setBeanImageFromUri("bean:example", uri)
        VmHarness.idleUntil("the original goes") { !original.exists() }
        assertContentEquals(photo, BeanImageStore.beanImageFile(app, "bean:example").readBytes())
    }

    @Test
    fun `the camera's original stays when the photo can't be stored`() {
        val vm = vm()
        val (uri, original) = shoot(vm, "bean:example")
        // A file where the photo folder goes: nothing can be stored there.
        File(app.filesDir, "bean-images-v2").apply { deleteRecursively() }.writeText("x")
        vm.setBeanImageFromUri("bean:example", uri)
        VmHarness.idleUntil("the notice") { "Couldn't save that photo" in vm.ui.value.userMessages }
        assertContentEquals(photo, original.readBytes())
    }

    @Test
    fun `a photo picked from another app keeps its original`() {
        val vm = vm()
        val picked = File(app.cacheDir, "share/example.jpg").apply { parentFile!!.mkdirs(); writeBytes(photo) }
        val uri = FileProvider.getUriForFile(app, "${coffee.crema.BuildConfig.APPLICATION_ID}.fileprovider", picked)
        vm.setBeanImageFromUri("bean:example", uri)
        VmHarness.idleUntil("the photo") { BeanImageStore.exists(app, "bean:example") }
        VmHarness.idle()
        assertContentEquals(photo, picked.readBytes())
    }
}
