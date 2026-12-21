package coffee.crema.persist

import kotlinx.coroutines.CoroutineStart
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
}
