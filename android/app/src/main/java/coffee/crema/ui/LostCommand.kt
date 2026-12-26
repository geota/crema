package coffee.crema.ui

import coffee.crema.ble.BleLink
import coffee.crema.ble.LinkEndedException
import coffee.crema.core.CommandWriteCharacteristicInner
import coffee.crema.core.lostCommandText
import coffee.crema.core.lostRequestName
import java.util.concurrent.atomic.AtomicBoolean

/**
 * What a person asked a device for, as a message names it ("the tare").
 * [onlyHere]: a setting only this device changes, so remotes don't hear of it.
 */
internal data class Asked(val what: String, val onlyHere: Boolean = false) {
    companion object {
        /** The machine state its output requests, which the core names. */
        val STATE = Asked("")

        /** What [request] was, if the person [asked] for it or it starts
         *  something ([lostRequestName]). */
        fun state(request: CommandWriteCharacteristicInner, asked: Boolean): Asked? =
            request.data.firstOrNull()?.let { lostRequestName(it, asked) }?.let(::Asked)
    }
}

/**
 * The one result of an [asked] command, whatever number of writes it takes. A
 * lost one is told of once, to the person here and to the remotes, whose own
 * tap it may have been. The core has the words ([lostCommandText]).
 */
internal class LostCommand(
    private val asked: Asked,
    private val device: String,
    private val tell: (text: String, toRemotes: Boolean) -> Unit,
) {
    private var sent = 0u
    private var unsent = 0u
    private var unsure = 0u
    private var linkLost = false
    private val told = AtomicBoolean(false)

    @Synchronized
    fun sent() {
        sent++
    }

    /** A write failed with [e], or its link had ended before it was tried. */
    @Synchronized
    fun failed(link: BleLink, e: Throwable? = null) {
        linkLost = linkLost || link.ended
        if (e == null || e is LinkEndedException && !e.mayHaveArrived) unsent++ else unsure++
    }

    /** All its writes are over: say so if one of them failed. */
    fun settle(stop: Boolean = false) {
        val text = synchronized(this) { lostCommandText(device, asked.what, sent, unsent, unsure, linkLost, stop) } ?: return
        if (told.compareAndSet(false, true)) tell(text, !asked.onlyHere)
    }

    companion object {
        val STOP = Asked("Stop")
    }
}
