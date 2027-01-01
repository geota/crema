package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.history.HistoryFixtures
import coffee.crema.history.Stage2Rule
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.zip.ZipInputStream
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/** The shot to match through the app: marked and unpinned by hand, in a backup, and back from one. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotToMatchVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val viewModels = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(viewModels)

    /** Two shots of one coffee and profile: "older" and "newer". */
    private fun vm(): MainViewModel {
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        val rows = listOf("older" to 1_790_000_000_000L, "newer" to 1_790_000_900_000L).map { (id, at) ->
            HistoryFixtures.rows(1, samplesPer = 8, start = at).single().copy(id = id, profileId = "profile:example", bean = null, brewMethod = null)
        }
        assertTrue(runBlocking { VmHarness.library(vm).historyStoreForTest.save(rows) })
        VmHarness.idleUntil("the rows") { VmHarness.rows(vm).size == 2 }
        return vm
    }

    private fun marks(vm: MainViewModel) = VmHarness.library(vm).matchMarks.value

    private fun pins(vm: MainViewModel) = VmHarness.rows(vm).filter { it.pinned }.map { it.id }.toSet()

    private fun mark(vm: MainViewModel, id: String, on: Boolean = true) {
        VmHarness.library(vm).markToMatch(id, on)
        VmHarness.idleUntil("$id marked: $on") { (id in marks(vm)) == on }
    }

    private fun lines(zip: ByteArray) = ZipInputStream(zip.inputStream()).use { z ->
        generateSequence { z.nextEntry }.first { it.name == "backup.jsonl" }
        z.readBytes().toString(Charsets.UTF_8).lines()
    }

    @Test fun `Unpin takes the mark too, and a note right after doesn't bring the pin back`() {
        val vm = vm()
        mark(vm, "older")
        assertEquals(setOf("older"), pins(vm))
        vm.setShotPinned("older", false)
        VmHarness.library(vm).updateShot("older", 0, "Example note")
        VmHarness.idleUntil("the unpin") { marks(vm).isEmpty() && pins(vm).isEmpty() }
        VmHarness.onMain("the note lands") { VmHarness.library(vm).historyStoreForTest.flush() }
        assertEquals("Example note" to false, VmHarness.rows(vm).first { it.id == "older" }.let { it.notes to it.pinned })
    }

    @Test fun `a mark or an unpin that fails says so and changes nothing`() {
        val vm = vm()
        mark(vm, "older")
        val history = VmHarness.library(vm).historyStoreForTest
        history.recipeHeadPending = { true }
        try {
            VmHarness.library(vm).markToMatch("newer", true)
            VmHarness.idleUntil("the mark's message") { "Couldn't change the shot to match. Try again." in vm.ui.value.userMessages }
            vm.setShotPinned("older", false)
            VmHarness.idleUntil("the unpin's message") { "Couldn't unpin the shot. Try again." in vm.ui.value.userMessages }
        } finally {
            history.recipeHeadPending = { false }
        }
        assertEquals(setOf("older") to setOf("older"), marks(vm) to pins(vm))
    }

    @Test fun `a backup carries the shot to match, a Merge keeps the one here and a Replace takes the backup's`() {
        val vm = vm()
        val plain = assertNotNull(VmHarness.backupBytes(vm))
        assertTrue(lines(plain).none { "matchMarks" in it })
        mark(vm, "older")
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        assertEquals(listOf("""{"ids":["older"],"kind":"matchMarks"}"""), lines(backup).filter { "matchMarks" in it })

        mark(vm, "newer")
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.MERGE)
        assertEquals(setOf("newer"), marks(vm), "Merge")
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals(setOf("older"), marks(vm), "Replace")
        assertTrue("older" in pins(vm))

        // Every shot is here already, and none is marked: a Merge still brings the mark.
        mark(vm, "older", on = false)
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.MERGE)
        assertEquals(setOf("older"), marks(vm), "Merge with none here")
        // A backup with no mark, Replaced, leaves none.
        VmHarness.restore(vm, plain, MainViewModel.RestoreMode.WIPE)
        assertEquals(emptySet(), marks(vm))
    }

    @Test fun `a Replace that stops before its shots keeps the mark here, and run again takes the backup's`() {
        val vm = vm()
        mark(vm, "older")
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        mark(vm, "newer")
        val library = VmHarness.library(vm)
        library.beforeRestoreRows = { error("stopped here") }
        try {
            VmHarness.onMain("the restore's plan") { vm.restoreBackupBytes(backup, MainViewModel.RestoreMode.WIPE) }
            VmHarness.idleUntil("the restore stops") { vm.ui.value.userMessages.any { it.startsWith("Restore stopped") } }
        } finally {
            library.beforeRestoreRows = null
        }
        assertEquals(setOf("newer"), marks(vm))
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals(setOf("older"), marks(vm))
    }
}
