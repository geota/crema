package coffee.crema.ui

import coffee.crema.ble.LinkEndedException
import coffee.crema.core.ScaleWriteKind

/**
 * Tells the person that a command never went out, because its device's link was
 * lost first: a start, a stop, a tare or a scale timer command is never sent on
 * a later link (owner, 2026-12-25). Settings, queries and heartbeats aren't
 * told of; the next connect sends them again.
 *
 * One of these per core output, or per stop: a command that is several writes
 * (some scales get their tare twice) is told of once.
 */
internal class LostCommands(private val tell: (String) -> Unit) {
    private val told = HashSet<String>()

    fun stop(mayHaveArrived: Boolean) =
        lost("DE1", "Stop", mayHaveArrived, " Press Stop on the machine if it is still running.")

    /** A requested-state write; only one that starts something is told of. */
    fun machineState(state: Int?, mayHaveArrived: Boolean) {
        STARTS[state]?.let { lost("DE1", it, mayHaveArrived) }
    }

    fun scale(device: String, kind: ScaleWriteKind?, mayHaveArrived: Boolean) = when (kind) {
        ScaleWriteKind.Tare -> lost(device, "Tare", mayHaveArrived)
        ScaleWriteKind.Timer -> lost(device, "the timer command", mayHaveArrived)
        ScaleWriteKind.Other, null -> Unit
    }

    private fun lost(device: String, what: String, mayHaveArrived: Boolean, then: String = "") {
        if (!synchronized(told) { told.add("$device $what") }) return
        tell("The $device lost its connection, so $what ${if (mayHaveArrived) "may not have arrived" else "wasn’t sent"}.$then")
    }

    companion object {
        /** The requested states that start or advance a flow, by the DE1's codes. */
        private val STARTS = mapOf(
            4 to "Start", 5 to "Steam", 6 to "Hot water", 10 to "Descale", 14 to "Skip",
            15 to "Flush", 16 to "Steam rinse", 18 to "Clean", 20 to "Air purge",
        )

        /** Whether the write that failed with [e] may have reached its device;
         *  null when [e] isn't the end of its link. */
        fun mayHaveArrived(e: Throwable): Boolean? = (e as? LinkEndedException)?.mayHaveArrived
    }
}
