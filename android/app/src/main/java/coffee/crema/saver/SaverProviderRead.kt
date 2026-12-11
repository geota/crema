package coffee.crema.saver

import android.os.CancellationSignal
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/** Provider calls can block even after cancellation (including a cursor's next
 *  window or a stream read). Stop awaiting them after a deadline, without
 *  spawning unlimited blocked IO tasks. Workers may only read provider data;
 *  a decoder receives an already-open private staging stream, never a path it
 *  can reopen after its caller closes and deletes that file. No grant/receipt,
 *  derived cache or durable copy writes take place on this worker.
 */
internal object SaverProviderRead {
    private fun worker(name: String) = ThreadPoolExecutor(
        1, 1, 30, TimeUnit.SECONDS, ArrayBlockingQueue(1),
        { task -> Thread(task, name).apply { isDaemon = true } },
    ).apply { allowCoreThreadTimeOut(true) }
    private val reads = worker("saver-provider-read")
    // CancellationSignal can itself make a provider IPC. Never wait for it
    // on the caller or let a stuck cancellation accumulate a queue either.
    private val cancellations = worker("saver-provider-cancel")

    suspend fun <T : Any> read(timeoutMs: Long = 30_000, block: (CancellationSignal) -> T?): T? =
        withTimeoutOrNull(timeoutMs) {
            suspendCancellableCoroutine { waiting ->
                val signal = CancellationSignal()
                try {
                    val task = reads.submit {
                        val result = try { block(signal) }
                        catch (e: Exception) { waiting.resumeWithException(e); return@submit }
                        waiting.resume(result)
                    }
                    waiting.invokeOnCancellation {
                        task.cancel(true)
                        reads.remove(task as Runnable)
                        try { cancellations.execute { signal.cancel() } }
                        catch (_: RejectedExecutionException) { /* Already a cancellation in progress. */ }
                    }
                } catch (_: RejectedExecutionException) {
                    waiting.resume(null)
                }
            }
        }

    fun check(signal: CancellationSignal) {
        signal.throwIfCanceled()
        if (Thread.currentThread().isInterrupted) throw IOException("Photo read cancelled")
    }
}
