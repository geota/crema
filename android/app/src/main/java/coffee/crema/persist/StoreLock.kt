package coffee.crema.persist

import kotlinx.coroutines.sync.Mutex

/**
 * One process-wide lock over the stores' bulk disk work: Erase all's disk
 * half, a restore's run and the startup load hold it; the history's load
 * and the other stores' own loads (the sync accounts', the recipes') wait
 * for it to be free before they read (review-947 follow-up 1).
 *
 * Process-wide, not per ViewModel: an erase outlives the ViewModel that
 * started it (#760), so a quick leave-and-return builds a new ViewModel
 * while the old erase still runs. Without the lock the new one could load a
 * store the erase hasn't reached yet (and save it back later), or restore a
 * backup the erase then deletes.
 *
 * Not reentrant: nothing that holds it may call another holder.
 */
object StoreLock {
    var mutex: Mutex = Mutex()
        private set

    /** Wait until no holder runs, without holding it: a store's own load
     *  outside the startup load. Free at a normal launch, so nothing waits. */
    suspend fun awaitFree() {
        mutex.lock()
        mutex.unlock()
    }

    /** Test seam: a fresh lock, so a hold a test parked on purpose (a
     *  simulated kill mid-erase) never blocks a later test's loads. */
    @androidx.annotation.VisibleForTesting
    internal fun resetForTest() {
        mutex = Mutex()
    }
}
