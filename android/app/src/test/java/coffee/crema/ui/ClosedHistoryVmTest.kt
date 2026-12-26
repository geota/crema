package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.history.DebitNow
import coffee.crema.history.HistoryAuthority
import coffee.crema.history.HistoryHealth
import coffee.crema.history.HistoryStore
import coffee.crema.history.Stage2Rule
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * Starts on which the shot history can't be used (#860, #1343): a shot made
 * then stays in sight, also after a restart, and once the history opens it is
 * there once, its coffee off its bag once.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ClosedHistoryVmTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private var store = ViewModelStore()
    private val dir get() = VmHarness.app().filesDir
    private val marker get() = File(dir, HistoryStore.SQLITE_MARKER_NAME)
    private val database get() = File(File(dir, HistoryStore.SQLITE_DIR), "history.db")

    @Before fun open() = coffee.crema.persist.SafeFile.openAllForTest()

    @After fun tearDown() {
        HistoryAuthority.afterUpsert = { _, _ -> }
        VmHarness.end(store)
    }

    private fun start(): MainViewModel = VmHarness.build(store).also {
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(it)
    }

    /** The app is closed, [between] happens, and it starts again. */
    private fun restart(between: () -> Unit = {}): MainViewModel {
        VmHarness.end(store)
        store = ViewModelStore()
        between()
        return start()
    }

    private fun health(vm: MainViewModel) = VmHarness.library(vm).historyHealthForTest
    private fun remaining(vm: MainViewModel): Float? {
        VmHarness.settleBags(vm)
        return VmHarness.ownState(vm).beans.single().remaining
    }

    private fun brew(vm: MainViewModel, doseG: Float = 18f, bag: String? = "a"): String = vm.addManualBrew(
        LibraryController.ManualBrewInput(
            method = "espresso", completedAtMs = 1_700_000_000_000, beanId = bag, doseG = doseG, waterG = null,
            yieldG = 36f, grind = null, brewTempC = null, durationMs = 28_000, rating = null, notes = null, nextPlan = null,
        ),
    ).also { VmHarness.idle(); runBlocking { VmHarness.library(vm).historyStoreForTest.flush() }; VmHarness.idle() }.id

    /** A bag of 200 g, in a history that has opened once. */
    private fun opened(): MainViewModel {
        val bag = newBean("Example bag", null, null, null, 0L).copy(id = "a", remaining = 200f, bagSize = 250f)
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(listOf(bag), emptyList(), "a")))
        return start().also { assertEquals(HistoryHealth.OK, health(it)); assertEquals(200f, remaining(it)) }
    }

    /** [file] can't be read: a directory is in its place until the answer is called. */
    private fun block(file: File): () -> Unit {
        val aside = File(file.path + ".test-aside")
        assertTrue(file.renameTo(aside))
        assertTrue(file.mkdirs())
        return { assertTrue(file.delete()); assertTrue(aside.renameTo(file)) }
    }

    private fun journalLines() = File(File(dir, HistoryStore.SQLITE_DIR), "pending.jsonl").readLines().size

    /**
     * [file] can't be read for two starts. A brew logged on the first and
     * another on the second, the first one's dose changed meanwhile, are both
     * in sight, and in the history once it opens.
     */
    private fun shotsWait(file: () -> File, closedAs: HistoryHealth = HistoryHealth.UNAVAILABLE) {
        opened()
        var unblock = {}
        val closed = restart { unblock = block(file()) }
        assertEquals(closedAs, health(closed))
        val first = brew(closed)
        assertEquals(listOf(first), VmHarness.rows(closed).map { it.id })

        val lines = journalLines()
        val still = restart()
        assertEquals(closedAs, health(still))
        assertEquals(listOf(first), VmHarness.rows(still).map { it.id }, "in sight after a restart")
        assertEquals(lines, journalLines(), "and not written again")
        VmHarness.onMain("the dose changed") { VmHarness.library(still).historyStoreForTest.update(first) { it.copy(doseG = 20f, debitNow = it.debitNow) } }
        val second = brew(still)

        val back = restart(unblock)
        assertEquals(HistoryHealth.OK, health(back))
        assertEquals(setOf(first, second), VmHarness.rows(back).map { it.id }.toSet())
        assertEquals(162f, remaining(back), "20 g and 18 g, each once")
        assertEquals(mapOf(first to 20f, second to 18f), VmHarness.rows(back).associate { it.id to it.bagDebitG })
        assertEquals(162f, remaining(restart()))
    }

    @Test fun `shots made while Crema can't tell which file is right wait whole, and take once`() = shotsWait({ marker })

    @Test fun `shots made while the history won't open wait whole, and take once`() = shotsWait({ database })

    @Test fun `with the file open again in the same session, a waiting shot lands and takes once`() {
        opened()
        var unblock = {}
        brew(restart { unblock = block(marker) })
        val vm = restart()
        unblock()
        VmHarness.onMain("try again") { VmHarness.library(vm).retryHistory() }
        VmHarness.idle()
        assertEquals(HistoryHealth.OK, health(vm))
        assertEquals(182f, remaining(vm))
        assertEquals(18f, VmHarness.rows(vm).single().bagDebitG)
        assertEquals(182f, remaining(restart()))
    }

    @Test fun `a dose changed while its waiting shot is being written stands, and moves the bag`() {
        opened()
        var unblock = {}
        val id = brew(restart { unblock = block(marker) })
        val vm = restart()
        unblock()
        val history = VmHarness.library(vm).historyStoreForTest
        var changed = false
        HistoryAuthority.afterUpsert = { _, _ ->
            if (!changed) {
                changed = true
                history.update(id) { it.copy(doseG = 20f, debitNow = it.debitNow ?: DebitNow(DebitNow.EDIT)) }
            }
        }
        VmHarness.onMain("try again") { VmHarness.library(vm).retryHistory() }
        VmHarness.idle()
        assertTrue(changed)
        runBlocking { history.flush() } // the edit's own save
        VmHarness.idle()
        assertEquals(180f, remaining(vm))
        assertEquals(20f, VmHarness.rows(vm).single().doseG)
        assertEquals(180f, remaining(restart()))
    }

    /**
     * The history opens with its row upgrade, and [edit] runs where its file
     * is attached and its rows aren't read yet, after a save asked for there.
     * The save waits for the rows: before, it ran, and dropped the waiting shot.
     */
    private fun editAsItOpens(savedAtOnce: Boolean) {
        opened()
        var unblock = {}
        val id = brew(restart { unblock = block(marker) })
        val vm = restart()
        unblock()
        val history = VmHarness.library(vm).historyStoreForTest
        val saves = java.util.concurrent.Executors.newCachedThreadPool()
        var edited: coffee.crema.history.ShotRow? = null
        var ran = false
        history.beforeUpgradedLoadForTest = {
            history.beforeUpgradedLoadForTest = null
            ran = true
            val save = saves.submit { runBlocking { history.flush() } }
            // With the lock held here it can't end; free, it ends at once.
            runCatching { save.get(500, java.util.concurrent.TimeUnit.MILLISECONDS) }
            edited = history.update(id) { it.copy(notes = "Example note") }
            if (savedAtOnce) saves.submit { runBlocking { history.flush() } }
        }
        VmHarness.onMain("try again") { VmHarness.library(vm).retryHistory() }
        saves.shutdown()
        VmHarness.idleUntil("the saves") { saves.isTerminated }
        VmHarness.idle()
        assertTrue(ran, "the row upgrade ran")
        assertEquals("Example note", edited?.notes, "the shot was there to edit")
        runBlocking { history.flush() }
        assertEquals("Example note", VmHarness.rows(vm).single().notes)
        assertEquals("Example note", VmHarness.rows(restart()).single().notes)
        assertEquals(182f, remaining(restart()))
    }

    @Test fun `an edit made as the history opens stands`() = editAsItOpens(savedAtOnce = false)

    @Test fun `so does one that is saved before the app goes on`() = editAsItOpens(savedAtOnce = true)

    private fun bagLater(restarts: Boolean) {
        opened()
        var unblock = {}
        var vm = restart { unblock = block(marker) }
        val id = brew(vm, bag = null)
        if (restarts) vm = restart()
        vm.setShotBean(id, "a")
        VmHarness.idle()
        runBlocking { VmHarness.library(vm).historyStoreForTest.flush() }
        val back = restart(unblock)
        assertEquals(182f, remaining(back))
        assertEquals(18f, VmHarness.rows(back).single().bagDebitG)
        // Stored now: another bag, or none, moves only what it took.
        back.setShotBean(id, null)
        VmHarness.idle()
        assertEquals(200f, remaining(back))
        assertEquals(200f, remaining(restart()))
    }

    @Test fun `a waiting shot that gets its bag before the history opens takes from it`() = bagLater(restarts = false)

    @Test fun `so does one that gets it after a restart`() = bagLater(restarts = true)

    /** A move to history.db that stopped part-way left a file there; then the marker can't be read. */
    @Test fun `with an unfinished move, a shot is charged and a deleted one stays deleted`() {
        HistoryStore.stage2Enabled = false
        val old = brew(opened(), bag = null)
        HistoryStore.stage2Enabled = true
        coffee.crema.history.HistoryFlip.FAULTS += coffee.crema.history.FlipFault.ALTER_ROW
        assertTrue(!VmHarness.library(restart()).historyStoreForTest.onHistoryDb)
        coffee.crema.history.HistoryFlip.FAULTS.clear()
        // What a kill part-way leaves.
        if (!database.exists()) database.writeBytes(ByteArray(0))
        var unblock = {}
        val vm = restart { unblock = block(marker) }
        assertEquals(HistoryHealth.UNAVAILABLE, health(vm))
        val kept = brew(vm)
        val gone = brew(vm)
        unblock()
        VmHarness.onMain("try again") { VmHarness.library(vm).retryHistory() }
        VmHarness.idle()
        assertEquals(HistoryHealth.OK, health(vm))
        VmHarness.library(vm).deleteShot(gone)
        VmHarness.idleUntil("deleted") { VmHarness.rows(vm).map { it.id }.toSet() == setOf(kept, old) && gone !in VmHarness.truthIds(vm) }
        val left = remaining(vm)
        val next = restart()
        assertTrue(VmHarness.library(next).historyStoreForTest.onHistoryDb, "the move went through")
        assertEquals(setOf(kept, old), VmHarness.rows(next).map { it.id }.toSet())
        assertEquals(164f, left)
        assertEquals(164f, remaining(next))
        assertEquals(18f, VmHarness.rows(next).single { it.id == kept }.bagDebitG)
    }

    @Test fun `a weight typed while Crema can't tell which file is right is refused, not lost`() {
        opened()
        var unblock = {}
        val vm = restart { unblock = block(marker) }
        vm.updateBean("a", "", null, VmHarness.ownState(vm).beans.single()) { it.copy(remaining = 90f) }
        VmHarness.idleUntil("the answer") { VmHarness.library(vm).historyStoreForTest.let { runBlocking { it.flush() }; true } }
        VmHarness.idle()
        assertEquals(200f, VmHarness.ownState(vm).beans.single().remaining)
        assertEquals(200f, remaining(restart(unblock)))
    }

    @Test fun `shots made after the history was lost stay in sight until the person chooses`() {
        opened()
        val vm = restart { for (end in listOf("", "-wal", "-shm")) File(database.path + end).delete() }
        assertEquals(HistoryHealth.LOST, health(vm))
        val id = brew(vm)
        val again = restart()
        assertEquals(HistoryHealth.LOST, health(again))
        assertEquals(listOf(id), VmHarness.rows(again).map { it.id })
        VmHarness.onMain("start empty") { VmHarness.library(again).resolveLostHistory(LibraryController.LostChoice.START_EMPTY) }
        VmHarness.idle()
        assertEquals(HistoryHealth.OK, health(again))
        assertEquals(listOf(id), VmHarness.rows(again).map { it.id })
        assertEquals(182f, remaining(again))
        assertEquals(182f, remaining(restart()))
    }
}
