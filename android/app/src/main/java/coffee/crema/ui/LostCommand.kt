package coffee.crema.ui

import coffee.crema.ble.BleLink
import coffee.crema.ble.LinkEndedException
import coffee.crema.core.CommandWriteCharacteristicInner
import coffee.crema.core.WriteTarget
import java.util.concurrent.atomic.AtomicBoolean

/**
 * What a person asked a device for, as a message names it ("the tare").
 * [onlyHere]: a setting only this device changes, so remotes don't hear of it.
 */
internal data class Asked(val what: String, val onlyHere: Boolean = false)

/**
 * The one result of an [asked] command, whatever number of writes it takes:
 * done, not sent, or it may have been sent. The last two are told once, to the
 * person here and to the remotes, whose own tap it may have been.
 */
internal class LostCommand(
    private val asked: Asked,
    private val device: String,
    private val tell: (text: String, toRemotes: Boolean) -> Unit,
) {
    private enum class Sent { YES, NO, MAYBE }

    private val writes = mutableListOf<Sent>()
    private var linkLost = false
    private val told = AtomicBoolean(false)

    @Synchronized
    fun sent() {
        writes += Sent.YES
    }

    /** A write failed with [e], or its link had ended before it was tried. */
    @Synchronized
    fun failed(link: BleLink, e: Throwable? = null) {
        linkLost = linkLost || link.ended
        writes += if (e == null || e is LinkEndedException && !e.mayHaveArrived) Sent.NO else Sent.MAYBE
    }

    /** All its writes are over: say so if one of them failed. [then]: what to
     *  do about it. */
    fun settle(then: String = "") {
        val text = synchronized(this) {
            val what = asked.what
            when {
                writes.all { it == Sent.YES } -> return
                writes.all { it == Sent.NO } -> "The $device lost its connection, so $what wasn\u2019t sent."
                linkLost -> "The $device lost its connection. ${what.replaceFirstChar(Char::uppercase)} may not have arrived."
                else -> "The $device didn\u2019t confirm $what. It may not have arrived."
            }
        }
        if (told.compareAndSet(false, true)) tell(text + then, !asked.onlyHere)
    }

    companion object {
        val STOP = Asked("Stop")
        const val STOP_BY_HAND = " If it is still running, stop it on the machine."

        /** A start the core sends on its own time: after a flush or a profile
         *  upload, or for a scale's button. Its asker is no longer at hand. */
        fun start(write: CommandWriteCharacteristicInner): Asked? =
            if (write.target != WriteTarget.De1RequestedState) null else STARTS[write.data.firstOrNull()?.toInt()]?.let(::Asked)

        /** The requested states that start a flow, by the DE1's codes. */
        private val STARTS = mapOf(4 to "the shot", 5 to "Steam", 6 to "Hot water", 15 to "the flush")
    }
}
