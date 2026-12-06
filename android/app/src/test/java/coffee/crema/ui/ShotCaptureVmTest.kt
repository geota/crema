package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.capture.ShotCaptureStore
import coffee.crema.history.HistoryStore
import coffee.crema.history.StoredShot
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * Android's per-shot captures (#645, review-759): a shot that leaves the
 * history takes its capture, Erase all leaves none, and the retention keeps
 * the newest N captured shots plus pinned ones, never touching an orphan.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotCaptureVmTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val store = ViewModelStore()

    @After fun tearDown() = VmHarness.end(store)

    private fun shot(id: String, at: Long, pinned: Boolean = false) =
        StoredShot(id = id, completedAtMs = at, durationMs = 28_000, brewMethod = "espresso", pinned = pinned)

    private fun vmWith(shots: List<StoredShot>): MainViewModel {
        val dir = VmHarness.app().filesDir
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(emptyList(), emptyList(), null)))
        runBlocking { HistoryStore(VmHarness.app(), coreJson).save(shots) }
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the history settled") { VmHarness.library(vm).historySettled }
        return vm
    }

    private val captures get() = ShotCaptureStore(VmHarness.app())

    @Test
    fun `a deleted shot takes its capture`() {
        val vm = vmWith(listOf(shot("a", 1_000), shot("b", 2_000)))
        captures.write("a", "x\n"); captures.write("b", "y\n")
        vm.deleteShot("a")
        VmHarness.idleUntil("the delete landed") { "a" !in captures.ids() }
        assertEquals(setOf("b"), captures.ids())
    }

    @Test
    fun `erase all leaves no capture file`() {
        val vm = vmWith(listOf(shot("a", 1_000)))
        captures.write("a", "x\n")
        runBlocking { VmHarness.library(vm).eraseStoredData() }
        assertFalse(File(VmHarness.app().filesDir, ShotCaptureStore.DIR).exists())
    }

    @Test
    fun `retention keeps the newest N and pinned shots, never an orphan`() {
        val vm = vmWith(listOf(shot("old-pinned", 1_000, pinned = true), shot("old", 2_000), shot("mid", 3_000), shot("new", 4_000)))
        for (id in listOf("old-pinned", "old", "mid", "new", "orphan")) captures.write(id, "x\n")
        vm.setBleSessionsKeep(2)
        VmHarness.idle()
        runBlocking { VmHarness.library(vm).pruneShotCaptures() }
        assertEquals(setOf("old-pinned", "mid", "new", "orphan"), captures.ids())
        assertTrue("old" !in captures.ids())
    }

    @Test
    fun `the captures zip has web's names, one per captured shot, none dropped on a clash`() {
        // Two shots in the same second, one with no capture.
        val vm = vmWith(listOf(shot("a", 1_790_000_000_000), shot("b", 1_790_000_000_400), shot("c", 1_790_000_100_000)))
        captures.write("a", "a\n"); captures.write("b", "b\n")
        val zip = runBlocking { vm.shotCapturesZip() }!!
        assertEquals(2, zip.included)
        assertEquals(1, zip.skipped)
        val names = java.util.zip.ZipInputStream(zip.bytes.inputStream()).use { z ->
            generateSequence { z.nextEntry }.map { it.name }.toList()
        }
        val stamp = captureEntryName(1_790_000_000_000).removeSuffix(".jsonl")
        assertEquals(setOf("$stamp.jsonl", "$stamp-2.jsonl"), names.toSet())
    }

    @Test
    fun `a duplicate name gets the next number`() {
        val taken = mutableSetOf<String>()
        assertEquals("x.jsonl", uniqueName("x.jsonl", taken))
        assertEquals("x-2.jsonl", uniqueName("x.jsonl", taken))
        assertEquals("x-3.jsonl", uniqueName("x.jsonl", taken))
    }
}
