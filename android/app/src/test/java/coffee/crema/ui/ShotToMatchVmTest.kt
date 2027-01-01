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
    private fun vm(edit: (coffee.crema.history.StoredShot) -> coffee.crema.history.StoredShot = { it }): MainViewModel {
        val vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        val rows = listOf("older" to 1_790_000_000_000L, "newer" to 1_790_000_900_000L).map { (id, at) ->
            HistoryFixtures.rows(1, samplesPer = 8, start = at).single().copy(id = id, profileId = "profile:example", bean = null, brewMethod = null).let(edit)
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

    @Test fun `a marked shot and its curve outlive Free up space after a Replace that stopped`() {
        val vm = vm()
        // In the backup the shot isn't pinned.
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        mark(vm, "older")
        val library = VmHarness.library(vm)
        library.beforeRestoreRows = { error("stopped here") }
        try {
            VmHarness.onMain("the restore's plan") { vm.restoreBackupBytes(backup, MainViewModel.RestoreMode.WIPE) }
            VmHarness.idleUntil("the restore stops") { vm.ui.value.userMessages.any { it.startsWith("Restore stopped") } }
        } finally {
            library.beforeRestoreRows = null
        }
        assertEquals(setOf("older"), pins(vm))
        val plan = assertNotNull(VmHarness.onMain("the plan") { vm.planFreeUp(1_800_000_000_000L) })
        assertEquals(listOf("newer"), plan.ids.toList())
        vm.freeUpSpace(plan, coffee.crema.history.FreeUpBackup.NONE)
        VmHarness.idleUntil("the delete") { VmHarness.truthIds(vm) == setOf("older") }
        assertEquals(8, VmHarness.whole(vm, "older").samples.size)
        assertEquals(setOf("older"), marks(vm))
    }

    @Test fun `a Merge takes no mark whose shot a damaged backup lost`() {
        val vm = vm()
        mark(vm, "older")
        val whole = assertNotNull(VmHarness.backupBytes(vm))
        vm.setShotPinned("older", false)
        VmHarness.idleUntil("the unpin") { marks(vm).isEmpty() && pins(vm).isEmpty() }
        val damaged = lines(whole).filterNot { "\"kind\":\"shot\"" in it && "\"id\":\"older\"" in it }
        assertTrue(damaged.size < lines(whole).size && damaged.any { "matchMarks" in it })
        val zip = java.io.ByteArrayOutputStream().also { out ->
            java.util.zip.ZipOutputStream(out).use {
                it.putNextEntry(java.util.zip.ZipEntry("backup.jsonl"))
                it.write(damaged.joinToString("\n").toByteArray())
            }
        }.toByteArray()
        VmHarness.restore(vm, zip, MainViewModel.RestoreMode.MERGE)
        assertEquals(emptySet<String>() to emptySet<String>(), marks(vm) to pins(vm))
        VmHarness.restore(vm, whole, MainViewModel.RestoreMode.MERGE)
        assertEquals(setOf("older"), marks(vm))
    }

    @Test fun `a history back from its snapshot has the live bags at once`() {
        // Pulled under one name, and renamed apart since.
        fun bag(id: String, name: String) = coffee.crema.beans.newBean(name, null, null, null, 0L).copy(id = id)
        java.io.File(VmHarness.app().filesDir, "beanLibrary.json").writeText(
            coreJson.encodeToString(coffee.crema.beans.BeanLibrary.serializer(), coffee.crema.beans.BeanLibrary(listOf(bag("bag-a", "One"), bag("bag-b", "Two")), emptyList(), "bag-a")),
        )
        var vm = vm { it.copy(bean = coffee.crema.core.ShotBean(beanId = if (it.id == "older") "bag-a" else "bag-b", name = "Example")) }
        mark(vm, "older")
        mark(vm, "newer")
        assertEquals(setOf("older", "newer"), marks(vm))
        viewModels.clear()
        VmHarness.idle()
        // The next day's first save takes the snapshot, and then the file is lost.
        val dir = java.io.File(VmHarness.app().filesDir, "no-such").parentFile!!.parentFile!!
        val snapshot = dir.walk().first { it.name == coffee.crema.history.Stage2Files.SNAPSHOT_NAME }
        assertTrue(snapshot.setLastModified(System.currentTimeMillis() - 86_400_000L))
        runBlocking {
            val next = coffee.crema.history.HistoryStore(VmHarness.app(), coreJson)
            next.loadAll()
            next.update("older") { it.copy(notes = "Example note") }
            assertTrue(next.flush())
            next.closeForTest()
        }
        snapshot.parentFile!!.listFiles()!!.filter { it.name.matches(Regex("history(-\\d+)?\\.db(-wal|-shm)?")) }.forEach { it.delete() }
        vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        // The libraries' own send has come and gone.
        VmHarness.advance(2_000)
        assertEquals(coffee.crema.history.HistoryHealth.LOST, vm.ui.value.historyHealth)
        VmHarness.awaitJob("the snapshot", vm.resolveLostHistory(LibraryController.LostChoice.SNAPSHOT))
        assertEquals(setOf("older", "newer"), marks(vm))
    }
}
