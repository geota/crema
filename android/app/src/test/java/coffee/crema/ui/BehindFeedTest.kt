package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.BehindPoint
import coffee.crema.core.BehindShot
import coffee.crema.core.BehindShots
import coffee.crema.core.GraphBehind
import coffee.crema.core.HistoryChangeKinds
import coffee.crema.core.HistoryChangeSet
import coffee.crema.persist.SafeFile
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/** [BehindFeed] on a real core, over a history whose answers the test holds back. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class BehindFeedTest {
    private val viewModels = ViewModelStore()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val reads = LinkedBlockingQueue<CompletableDeferred<BehindShots>>()
    private lateinit var vm: MainViewModel
    private lateinit var feed: BehindFeed

    @Before fun open() {
        SafeFile.openAllForTest()
        vm = VmHarness.build(viewModels)
        VmHarness.awaitStartupLoaded(vm)
        vm.setActiveProfile(vm.ui.value.profiles.first().id)
        VmHarness.settleCup(vm)
        // The ViewModel's own feed has had its say: the history is empty.
        VmHarness.advance(1_000)
        feed = BehindFeed(
            scope, coreJson, VmHarness.bridge(vm),
            object : BehindReads {
                override suspend fun liveIn() = true
                override suspend fun shots(pair: String) =
                    coreJson.encodeToString(BehindShots.serializer(), CompletableDeferred<BehindShots>().also(reads::add).await())
                override suspend fun curve(id: String): String? = null
            },
            busy = { false }, log = {},
        )
    }

    @After fun close() {
        scope.cancel()
        VmHarness.end(viewModels)
    }

    private fun shot(id: String) = BehindShot(id, 1, 36f, 30_000u, listOf(BehindPoint(0u, 1f, 1f, null)))
    private fun asked() = assertNotNull(reads.poll(10, TimeUnit.SECONDS), "a read")
    private fun next(setting: GraphBehind) = feed.drawn(setting, shotShown = false)?.id
    private fun marks(upserted: List<String> = emptyList(), deleted: List<String> = emptyList()) =
        HistoryChangeSet(1uL, upserted, deleted, HistoryChangeKinds(deleted.isNotEmpty(), 0u, upserted.isNotEmpty(), false, false, false, true))

    /** "a" is marked and the last one. */
    private fun known() {
        feed.refresh()
        asked().complete(BehindShots(shot("a"), shot("a")))
        VmHarness.idleUntil("a behind the next shot") { next(GraphBehind.Marked) == "a" }
    }

    @Test fun `a shot started before the new mark is read has nothing behind it`() {
        known()
        feed.changed(marks(upserted = listOf("b")))
        val read = asked()
        assertNull(next(GraphBehind.Marked))
        assertEquals("a", next(GraphBehind.Last), "the last shot is the same")
        VmHarness.startShot(vm)
        assertNull(feed.drawn(GraphBehind.Marked, shotShown = true))
        read.complete(BehindShots(shot("b"), shot("a")))
        // The running shot's stay as they were.
        assertNull(feed.drawn(GraphBehind.Marked, shotShown = true))
        assertEquals("a", feed.drawn(GraphBehind.Last, shotShown = true)?.id)
    }

    @Test fun `an answer asked for before a delete is dropped`() {
        known()
        feed.refresh()
        val before = asked()
        feed.changed(marks(deleted = listOf("a")))
        assertNull(next(GraphBehind.Last))
        before.complete(BehindShots(shot("a"), shot("a")))
        // Its turn is over once the next read begins.
        val after = asked()
        assertNull(next(GraphBehind.Marked))
        assertNull(next(GraphBehind.Last))
        after.complete(BehindShots(null, shot("c")))
        VmHarness.idleUntil("c behind the next shot") { next(GraphBehind.Last) == "c" }
    }

    @Test fun `a mark taken off stays off when the history can't be read after it`() {
        known()
        feed.changed(marks())
        asked().completeExceptionally(IllegalStateException("closed"))
        // The next ask is taken once the failed one is done.
        feed.refresh()
        asked()
        assertNull(next(GraphBehind.Marked))
        assertEquals("a", next(GraphBehind.Last))
    }
}
