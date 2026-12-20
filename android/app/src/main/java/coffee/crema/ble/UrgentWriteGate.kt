package coffee.crema.ble

import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import java.util.concurrent.ConcurrentHashMap

/**
 * The stop-write preemption lane (issue #15).
 *
 * Nordic serialises every GATT operation of a peripheral under its
 * `OperationMutex` — fair FIFO with no priority concept — so ANY in-flight
 * operation on the DE1 makes the one write that must not wait (the shot
 * stop) queue behind it: up to the 5 s write timeout behind a single wedged
 * op. The queue cannot be jumped, but it can be *emptied*: every
 * non-critical write registers its coroutine here for the duration of the
 * transport call, and an urgent write first cancels them all. Cancellation
 * is safe by construction — each write already runs under `withTimeout`, so
 * its transport op is cancellable and Nordic's `withLock` releases the mutex
 * on cancellation — which frees the link for the stop within milliseconds
 * instead of seconds. (Until 2.0.0-beta10 the mutex was one process-global
 * singleton, so scale writes queued the stop too; they still register,
 * because they share the radio.)
 *
 * Urgent writes do NOT register, so a stop can never preempt another stop
 * (the enforcer's 1 s re-commands flow through the same lane).
 *
 * The cost of a preemption is one failed non-critical write (a keep-awake
 * poke, a scale LCD tweak) — logged by its own caller, retried by its own
 * cadence, and worth strictly less than a pour running past its target.
 *
 * ## Why preempted writes are NOT re-queued
 *
 * Deliberate. Every preemptible class is either periodic and self-healing on
 * its own cadence (keep-awake pokes: 60 s; scale heartbeats: 2–4 s against
 * ≥5 s firmware timeouts — the next beat IS the retry) or wrong to replay
 * after a stop: re-issuing a preempted tare would zero a full cup, and
 * re-issuing a preempted UserPresent poke would prod awake the machine the
 * stop just told to idle. A failed profile-frame write is not silent either —
 * the upload state machine stalls visibly without its FrameAck. Replaying
 * stale writes after the world changed is a bug factory; dropping them is
 * the correct semantics.
 */
object UrgentWriteGate {
    private const val TAG = "UrgentWriteGate"

    private val inFlight = ConcurrentHashMap<Job, String>()

    /** The cancellation an urgent write injects into a preempted one — typed,
     *  so the dropped write's own catch can tell "preempted by a stop" apart
     *  from ordinary scope teardown and log it to the app's event log. */
    class WritePreempted(reason: String) : CancellationException("preempted by $reason")

    /** Run [block] (one non-critical write) as preemptible. No registration
     *  when the caller has no job ([job] null).
     *
     *  Only the write itself is registered — a child job around [block] —
     *  never the caller's job: an Android `CoreOutput` runs all its DE1 writes
     *  on one coroutine, and a stop must drop the in-flight write, not every
     *  write queued behind it (cohort review 2026-10-28, #6 #4). A preempted
     *  write surfaces to the caller as [WritePreempted] while the caller
     *  itself stays active, so the caller can log it and go on. */
    suspend fun <T> preemptible(job: Job?, label: String, block: suspend () -> T): T {
        if (job == null) return block()
        return coroutineScope {
            // Started only once it is registered: a stop that comes as the
            // write starts must already find it here.
            val write = async(start = CoroutineStart.LAZY) { block() }
            inFlight[write] = label
            try {
                write.await()
            } finally {
                inFlight.remove(write)
            }
        }
    }

    /**
     * Cancel every registered non-critical write so the global GATT mutex
     * frees for the caller's urgent write. Returns the labels of what was
     * dropped — the urgent caller surfaces them in the app event log, so a
     * field report shows exactly which writes were sacrificed (and each
     * dropped write's own catch logs its side too).
     */
    fun preempt(reason: String): List<String> {
        if (inFlight.isEmpty()) return emptyList()
        val dropped = mutableListOf<String>()
        inFlight.forEach { (job, label) ->
            Log.i(TAG, "Preempting in-flight $label for $reason")
            dropped += label
            job.cancel(WritePreempted(reason))
            // Only what was cancelled: one registered meanwhile stays known.
            inFlight.remove(job)
        }
        return dropped
    }
}
