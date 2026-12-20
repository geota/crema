package coffee.crema

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.CoroutineContext

/**
 * [inner] (Dispatchers.Default unless given), counting what it has been handed
 * and not yet run. [awaitIdle] waits until that is nothing: every coroutine on
 * it has run as far as it can and is suspended, on a gate, a lock or a reply.
 *
 * For a test that asserts something has NOT happened (nothing written before a
 * load, no second timer): wait for the calls under test to be idle, then
 * assert, rather than sleep and hope they got that far. A coroutine away on
 * another dispatcher (an IO hop) counts again once it is resumed here.
 */
internal class TrackedDispatcher(private val inner: CoroutineDispatcher = Dispatchers.Default) : CoroutineDispatcher() {
    private val pending = AtomicInteger()

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        pending.incrementAndGet()
        inner.dispatch(context) {
            try {
                block.run()
            } finally {
                pending.decrementAndGet()
            }
        }
    }

    /** Nothing handed to this dispatcher is waiting to run or running. */
    val idle: Boolean get() = pending.get() == 0

    /** Wait until [idle]; fail naming [what] after [timeoutMs]. */
    fun awaitIdle(what: String, timeoutMs: Long = 10_000) = waitUntil(what, timeoutMs) { idle }
}

/**
 * Wait until every child of this job has finished, children they launch too;
 * fail naming [what] after [timeoutMs]. For a step whose work all ends (no
 * timer or gate left waiting): the positive marker that it has been processed.
 */
internal fun Job.awaitChildren(what: String, timeoutMs: Long = 10_000) {
    val done = runBlocking {
        withTimeoutOrNull(timeoutMs) {
            while (true) {
                val running = children.toList()
                if (running.isEmpty()) break
                running.joinAll()
            }
            true
        }
    }
    checkNotNull(done) { "Timed out after ${timeoutMs}ms waiting for $what" }
}
