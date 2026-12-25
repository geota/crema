package coffee.crema.persist

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.assertEquals

/** The newest snapshot wins: a save launched later lands later. */
class SaveOrderTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test
    fun `saves land in the order they were called`() = runBlocking {
        val target = tmp.newFile("store.json")
        val landed = CopyOnWriteArrayList<Int>()
        val saves = (1..50).map { n ->
            launch(start = CoroutineStart.UNDISPATCHED) { inSaveOrder(target) { landed += n } }
        }
        saves.forEach { it.join() }
        assertEquals((1..50).toList(), landed.toList())
    }

    @Test
    fun `an erase after a save leaves nothing`() = runBlocking {
        val target = tmp.newFile("store.json")
        // The save is held until the erase has been asked for behind it.
        val queued = java.util.concurrent.CountDownLatch(1)
        val save = launch(start = CoroutineStart.UNDISPATCHED) {
            inSaveOrder(target) {
                queued.await(10, java.util.concurrent.TimeUnit.SECONDS)
                saveItem(target, "[1]")
            }
        }
        // Undispatched: it takes its place in the queue before this returns.
        val erase = launch(start = CoroutineStart.UNDISPATCHED) { inSaveOrder(target) { eraseStore(target) } }
        queued.countDown()
        save.join()
        erase.join()
        assertEquals(false, target.exists())
    }

    /** A test that blocked Main on a save, or on an erase, hung the run until its 40-minute limit. */
    @Test(timeout = 20_000)
    fun `a save asked for on a thread that then blocks on the next one still gives up its turn`() {
        val target = tmp.newFile("store.json")
        val release = java.util.concurrent.CountDownLatch(1)
        val landed = CopyOnWriteArrayList<Int>()
        // One thread, as Main is.
        java.util.concurrent.Executors.newSingleThreadExecutor().asCoroutineDispatcher().use { main ->
            val done = CoroutineScope(main).launch {
                launch(start = CoroutineStart.UNDISPATCHED) {
                    inSaveOrder(target) {
                        release.await()
                        landed += 1
                    }
                }
                runBlocking {
                    launch(start = CoroutineStart.UNDISPATCHED) { inSaveOrder(target) { landed += 2 } }
                    release.countDown()
                }
            }
            runBlocking { done.join() }
        }
        assertEquals(listOf(1, 2), landed.toList())
    }
}
