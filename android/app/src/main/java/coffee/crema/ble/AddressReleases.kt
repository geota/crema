package coffee.crema.ble

import kotlinx.coroutines.Job
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The link releases still running per device address, so a new connect to a
 * device waits until its previous owner has let go of it.
 *
 * A release is the end of a session that held the device: a user Disconnect's
 * transport teardown, or a replaced session's cancelled attempt closing its
 * GATT. Both end in an address-wide `disconnect` that would tear down a
 * replacement link started before them (Cancel or Forget, then Reconnect at
 * once; Swap roles moving a scale from one manager to the other). The managers
 * that may hold the same device share one instance ([Shared]).
 */
class AddressReleases {
    private val pending = HashMap<String, MutableSet<Job>>()

    /** [job] releases [address]; a connect to it waits for the job to end. */
    fun track(address: String, job: Job) {
        val key = address.uppercase()
        synchronized(pending) { pending.getOrPut(key) { mutableSetOf() }.add(job) }
        job.invokeOnCompletion {
            synchronized(pending) {
                val jobs = pending[key] ?: return@synchronized
                jobs.remove(job)
                if (jobs.isEmpty()) pending.remove(key)
            }
        }
    }

    /** Wait (up to [timeoutMs]) for every release of [address] tracked so far. */
    suspend fun awaitReleased(address: String, timeoutMs: Long = RELEASE_WAIT_MS) {
        val jobs = synchronized(pending) { pending[address.uppercase()]?.toList() }.orEmpty()
        if (jobs.isEmpty()) return
        withTimeoutOrNull(timeoutMs) { jobs.forEach { it.join() } }
    }

    companion object {
        /** The process-wide instance both scale managers use. */
        val Shared = AddressReleases()

        /** A release that takes longer than this is waited for no more: the
         *  transport bounds its own disconnect, so it is wedged. */
        const val RELEASE_WAIT_MS = 5_000L
    }
}
