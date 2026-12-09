package coffee.crema.ui

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * Swap roles' reconnect (#665): after both links dropped, wait for both
 * transports to let their device go, then connect both in their new roles.
 * A Disconnect (or Forget) during that wait [cancel]s it, so a scale the user
 * just disconnected isn't connected again. Main thread.
 */
internal class SwapReconnect(private val scope: CoroutineScope) {
    private var job: Job? = null
    val isActive: Boolean get() = job?.isActive == true

    /** Wait for [release], then [connect]; a running one is replaced. */
    fun start(release: suspend () -> Unit, connect: () -> Unit) {
        job?.cancel()
        job = scope.launch {
            release()
            connect()
        }
    }

    /** Drop a pending reconnect: nothing connects. */
    fun cancel() {
        job?.cancel()
        job = null
    }
}
