package coffee.crema.ble

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext

/** Which device a link attempt is for, in the order the radio serves them. */
enum class LinkRole(
    /** Lower goes first. */
    val rank: Int,
    /** Waits while a shot runs, so the stop path has the radio to itself. */
    val waitsDuringShot: Boolean,
    /** A scale: its 20-byte frames need no larger MTU. */
    val isScale: Boolean,
) {
    DE1(0, waitsDuringShot = false, isScale = false),
    CUP_SCALE(1, waitsDuringShot = false, isScale = true),
    DOSE_SCALE(2, waitsDuringShot = true, isScale = true),
    GRINDER(3, waitsDuringShot = true, isScale = false),
}

/** How a link attempt may start ([LinkRequest]). */
sealed interface Admission {
    /** Only once the device has been seen advertising within
     *  [LinkScheduler.FRESH_MS]; gives up after [waitMs] of scanning. */
    data class Sighted(val waitMs: Long) : Admission

    /** Without a sighting: the user's Retry, or a link the stack still holds.
     *  The attempt is capped at [capMs]. */
    data class Direct(val capMs: Long) : Admission

    /** The OS's background connect (autoConnect): not a foreground connect,
     *  so it neither waits for the slot nor holds it. */
    data object Pending : Admission
}

/** One link attempt (connect, discovery, subscribe) asking for the radio. */
data class LinkRequest(
    val role: LinkRole,
    val device: BleTransport.DeviceHandle,
    val admission: Admission,
    /** A kick or the user asked: first in the queue, and the scan runs fast. */
    val urgent: Boolean = false,
) {
    val address: String get() = device.address
}

/** The device wasn't seen advertising, so the attempt never connected. */
class DeviceNotSeenException(address: String, waitMs: Long) :
    BleLinkException("$address not seen advertising within ${waitMs / 1000}s")

/** The role of the link attempt running in this coroutine, for the transport's
 *  connect options ([LinkRole.isScale]). */
class AdmittedLink(val role: LinkRole) : AbstractCoroutineContextElement(Key) {
    companion object Key : CoroutineContext.Key<AdmittedLink>
}

/**
 * Hands the radio to one link attempt at a time (Decenza's single GATT queue;
 * decaid's scan pause), so the DE1 and up to three accessories don't connect
 * over each other or over a fast scan:
 *
 *  - **One slot.** Connect, discovery and the notification setup of one
 *    device run alone, in [LinkRole] order (DE1, cup scale, dose scale,
 *    grinder); a kick or the user's Retry goes first. Each holder is capped
 *    ([ATTEMPT_MS], or a [Admission.Direct]'s own cap), so nothing holds the
 *    radio for long.
 *  - **Seen first.** A [Admission.Sighted] attempt takes the slot only once the
 *    device was heard advertising within [FRESH_MS]. A connect to an absent or
 *    sleeping device used to hold the initiator for 10 s or more and starve
 *    the others (Decenza #1303).
 *  - **Scan paused.** The shared scan stops when the slot is taken and the
 *    connect waits [PAUSE_MS] after it, as decaid does (a fast scan starves
 *    the connection initiator). Devices already seen connect back to back;
 *    the scan starts again once no one waiting can go.
 *  - **Shots.** While a shot runs, the dose scale and the grinder wait.
 *  - **Scan speed.** [lowLatency] while the app is in front or someone urgent
 *    waits; balanced in the background (decaid).
 */
internal class LinkScheduler<P : Any>(
    private val scope: CoroutineScope,
    private val nowMs: () -> Long,
    /** Keeps the shared scan running for as long as it is collected. */
    private val keepScanning: suspend () -> Unit,
    /** Whether [address] is a device this app connects (it has a handle).
     *  Only those, and addresses an attempt waits for, are recorded: an
     *  unfiltered scan hears every phone nearby, and their random addresses
     *  rotate, so recording all of them would grow without bound. */
    private val isKnown: (address: String) -> Boolean,
    /** A physical scan is up now. */
    private val scanRunning: StateFlow<Boolean>,
    private val log: (String) -> Unit = {},
    private val freshMs: Long = FRESH_MS,
    private val pauseMs: Long = PAUSE_MS,
    private val attemptMs: Long = ATTEMPT_MS,
    private val startWaitMs: Long = SharedScan.START_WAIT_MS,
) {
    private class Waiter(val request: LinkRequest, val seq: Long) {
        val key = request.address.uppercase()
    }

    private val lock = Any()
    private var seq = 0L
    private val waiting = mutableListOf<Waiter>()
    private var holder: Waiter? = null
    private var shotActive = false
    private var shotSince = 0L
    private var foreground = true

    /** When the scan was paused for the slot, or null while it may run. */
    private var pausedAt: Long? = null

    /** Last advertisement heard per known address (upper case). */
    private val lastSeen = HashMap<String, Long>()

    /** What each known address last advertised as (the transport's peripheral). */
    private val lastPayload = HashMap<String, P>()

    /** Bumped on every change a waiter may be waiting for. */
    private val changes = MutableStateFlow(0L)

    private val _scanPaused = MutableStateFlow(false)

    /** The shared scan must stop: a link attempt holds the radio. */
    val scanPaused: StateFlow<Boolean> = _scanPaused.asStateFlow()

    private val _lowLatency = MutableStateFlow(true)

    /** Scan in low-latency mode (else balanced). */
    val lowLatency: StateFlow<Boolean> = _lowLatency.asStateFlow()

    /**
     * An advertisement from [address] was heard, as [seen] (the transport's
     * peripheral, kept for [lastSighting]). Recorded only for a known device
     * or one an attempt waits for; stale sightings are dropped as new ones
     * come in, so both maps stay as small as the set of devices this app
     * connects.
     */
    fun sighted(address: String, seen: P? = null) {
        val key = address.uppercase()
        synchronized(lock) {
            val waitedFor = waiting.any { it.key == key }
            if (!waitedFor && !isKnown(address)) return
            val now = nowMs()
            lastSeen[key] = now
            if (seen != null) lastPayload[key] = seen
            evictStaleLocked(now)
            if (waitedFor) bumpLocked()
        }
    }

    /** What [address] last advertised as, while its sighting is kept. */
    fun lastSighting(address: String): P? = synchronized(lock) { lastPayload[address.uppercase()] }

    /** Sightings and payloads kept now (for tests). */
    internal fun sightingCount(): Int = synchronized(lock) { maxOf(lastSeen.size, lastPayload.size) }

    /** Drop sightings past the freshness window, except those an attempt
     *  waits on (while the scan is paused they still count, see [freshLocked]). */
    private fun evictStaleLocked(now: Long) {
        val stale = lastSeen.filter { (k, at) -> now - at > freshMs && waiting.none { it.key == k } }.keys
        for (k in stale) {
            lastSeen.remove(k)
            lastPayload.remove(k)
        }
    }

    fun setForeground(on: Boolean) = synchronized(lock) {
        foreground = on
        bumpLocked()
    }

    fun setShotActive(on: Boolean) = synchronized(lock) {
        if (shotActive == on) return@synchronized
        shotActive = on
        shotSince = nowMs()
        if (on) log("A shot runs: the dose scale and grinder wait to connect")
        bumpLocked()
    }

    /**
     * Run one link attempt [block] once [request] may have the radio, and give
     * the radio back after. Throws [DeviceNotSeenException] when a sighted
     * attempt's device never advertised, and [BleLinkException] when the
     * attempt overran its cap.
     */
    suspend fun <T> admit(request: LinkRequest, block: suspend () -> T): T {
        val admission = request.admission
        if (admission is Admission.Pending) return withContext(AdmittedLink(request.role)) { block() }
        val w = synchronized(lock) {
            Waiter(request, seq++).also {
                waiting += it
                bumpLocked()
            }
        }
        val settle: Long
        // A sighted attempt keeps the scan running while it waits.
        val scanning = if (admission is Admission.Sighted) {
            scope.launch(start = CoroutineStart.UNDISPATCHED) { keepScanning() }
        } else {
            null
        }
        try {
            settle = awaitSlot(w)
        } catch (t: Throwable) {
            synchronized(lock) {
                waiting -= w
                resumeScanIfIdleLocked()
                bumpLocked()
            }
            throw t
        } finally {
            scanning?.cancel()
        }
        try {
            if (settle > 0) delay(settle)
            val cap = (admission as? Admission.Direct)?.capMs ?: attemptMs
            val done = withTimeoutOrNull(cap) { Result(withContext(AdmittedLink(request.role)) { block() }) }
            return done?.value ?: throw BleLinkException("${request.address} did not connect within ${cap / 1000.0}s")
        } finally {
            synchronized(lock) {
                if (holder === w) holder = null
                resumeScanIfIdleLocked()
                bumpLocked()
            }
        }
    }

    private class Result<T>(val value: T)

    /** Wait until [w] holds the slot; returns how long to let the paused scan settle. */
    private suspend fun awaitSlot(w: Waiter): Long {
        val sighted = w.request.admission as? Admission.Sighted
        // A sighted attempt's wait counts from when a scan is up, so a start
        // held back by the scan budget or Bluetooth doesn't use it up.
        if (sighted != null && !freshLocked(w)) {
            withTimeoutOrNull(startWaitMs) { scanRunning.first { it } }
                ?: throw DeviceNotSeenException(w.request.address, sighted.waitMs)
        }
        val deadline = sighted?.let { nowMs() + it.waitMs }
        while (true) {
            val seen = changes.value
            synchronized(lock) {
                if (holder == null && bestLocked() === w) {
                    holder = w
                    waiting -= w
                    val now = nowMs()
                    val pausedSince = pausedAt
                    val settle = if (pausedSince != null) {
                        (pauseMs - (now - pausedSince)).coerceAtLeast(0)
                    } else if (scanRunning.value) {
                        pausedAt = now
                        pauseMs
                    } else {
                        pausedAt = now
                        0L
                    }
                    _scanPaused.value = true
                    updateSpeedLocked()
                    return settle
                }
            }
            val left = deadline?.let { it - nowMs() }
            if (left != null && left <= 0 && !freshLocked(w)) {
                throw DeviceNotSeenException(w.request.address, sighted.waitMs)
            }
            // Wake on any change; a sighted waiter also wakes at its deadline.
            if (left != null && left > 0) {
                withTimeoutOrNull(left) { changes.first { it != seen } }
            } else {
                changes.first { it != seen }
            }
        }
    }

    private fun freshLocked(w: Waiter): Boolean = synchronized(lock) {
        val at = lastSeen[w.key] ?: return false
        // While the scan is paused for the slot, a sighting counts from when
        // it stopped: the devices seen before it connect back to back.
        val ref = pausedAt ?: nowMs()
        ref - at <= freshMs
    }

    private fun eligibleLocked(w: Waiter): Boolean {
        // Capped, so a shot whose end never arrived can't hold them for good.
        if (shotActive && w.request.role.waitsDuringShot && nowMs() - shotSince < SHOT_HOLD_MAX_MS) return false
        return w.request.admission !is Admission.Sighted || freshLocked(w)
    }

    private fun bestLocked(): Waiter? = waiting
        .filter { eligibleLocked(it) }
        .minWithOrNull(compareBy<Waiter>({ if (it.request.urgent) 0 else 1 }, { it.request.role.rank }, { it.seq }))

    /** No holder and no one who can go now: let the scan run again. */
    private fun resumeScanIfIdleLocked() {
        if (holder != null || bestLocked() != null) return
        pausedAt = null
        _scanPaused.value = false
        updateSpeedLocked()
    }

    private fun updateSpeedLocked() {
        _lowLatency.value = foreground || waiting.any { it.request.urgent }
    }

    private fun bumpLocked() {
        updateSpeedLocked()
        changes.value = changes.value + 1
    }

    companion object {
        /** A sighting this recent lets an attempt connect (2 s). */
        const val FRESH_MS = 2_000L

        /** The scan is stopped this long before a connect (decaid df7fbaac). */
        const val PAUSE_MS = 300L

        /** The longest one attempt may hold the radio: connect, discovery and
         *  notification setup (Decenza's 20 s scale connection timeout). */
        const val ATTEMPT_MS = 20_000L

        /** The user's Retry: one direct connect, capped like Decenza's
         *  foreground scale connect (kScaleDirectConnectAbortMs). */
        const val USER_RETRY_MS = 4_000L

        /** The longest a shot holds the dose scale and grinder back. */
        const val SHOT_HOLD_MAX_MS = 3 * 60_000L

        /** How long a sighted attempt looks for its device. */
        const val SIGHTING_WAIT_MS = 12_000L
    }
}
