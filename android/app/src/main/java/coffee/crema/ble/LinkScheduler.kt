package coffee.crema.ble

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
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
    THERMOMETER(4, waitsDuringShot = true, isScale = false),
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
 * decaid's scan pause), so the DE1 and up to four accessories don't connect
 * over each other or over a fast scan:
 *
 *  - **One slot.** Connect, discovery and the notification setup of one
 *    device run alone. Among the attempts that can go now, the DE1 always
 *    goes first, then the cup scale, the dose scale, the grinder and the milk
 *    thermometer; within a role a kick or the user's Retry goes first. An attempt that can't go yet
 *    (its device unseen) never holds up one that can. Each holder is capped
 *    ([ATTEMPT_MS], or a [Admission.Direct]'s own cap), and a holder that
 *    fails after it started closes its link before the slot is handed on.
 *  - **Seen first.** A [Admission.Sighted] attempt takes the slot only if the
 *    device was heard advertising within [FRESH_MS] of the grant. A connect
 *    to an absent or sleeping device used to hold the initiator for 10 s or
 *    more and starve the others (Decenza #1303).
 *  - **Scan paused.** The shared scan stops when the slot is taken and the
 *    connect waits [PAUSE_MS] after it, as decaid does (a fast scan starves
 *    the connection initiator). It starts again as soon as no one waiting
 *    can go.
 *  - **Shots.** While a shot runs (at most [SHOT_HOLD_MAX_MS]), the dose scale,
 *    the grinder and the thermometer wait, and their background connects are withdrawn until
 *    it ends.
 *  - **Scan speed.** [lowLatency] while the app is in front or someone urgent
 *    waits; balanced in the background (decaid).
 *
 * Every waiter waits in one loop that any change wakes (a sighting, the scan
 * coming up, a release, a shot starting or ending) or a timer (its sighting
 * deadline, the shot hold's end).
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
    private val releaseCapMs: Long = RELEASE_CAP_MS,
) {
    private class Waiter(val request: LinkRequest, val seq: Long, now: Long) {
        val key = request.address.uppercase()

        /** How long the physical scan has run while it waited, before
         *  [scanningSince]: a sighted wait counts only scanning time, so a
         *  scan held off by the start budget or paused for another device's
         *  connect never fails it as unseen. */
        var scannedMs = 0L

        /** Since when the scan has been running, or null while it is off. */
        var scanningSince: Long? = null

        /** Since when the scan has been off while it was allowed to run:
         *  bounded by the scan start's own wait, so a scan that never comes
         *  back doesn't leave it waiting for good. */
        var downSince: Long = now

        fun scanned(now: Long): Long = scannedMs + (scanningSince?.let { now - it } ?: 0L)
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

    init {
        // The waiters' scan clocks run only while the physical scan does.
        scope.launch {
            scanRunning.collect { up ->
                synchronized(lock) {
                    val now = nowMs()
                    for (w in waiting) markScanLocked(w, up && pausedAt == null, now)
                    bumpLocked()
                }
            }
        }
    }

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
            val waiters = waiting.filter { it.key == key }
            if (waiters.isEmpty() && !isKnown(address)) return
            val now = nowMs()
            lastSeen[key] = now
            if (seen != null) lastPayload[key] = seen
            evictStaleLocked(now)
            if (waiters.isEmpty()) return
            bumpLocked()
        }
    }

    /** What [address] last advertised as, while its sighting is kept. */
    fun lastSighting(address: String): P? = synchronized(lock) { lastPayload[address.uppercase()] }

    /** Sightings and payloads kept now (for tests). */
    internal fun sightingCount(): Int = synchronized(lock) { maxOf(lastSeen.size, lastPayload.size) }

    fun setForeground(on: Boolean) = synchronized(lock) {
        foreground = on
        bumpLocked()
    }

    fun setShotActive(on: Boolean) = synchronized(lock) {
        if (shotActive == on) return@synchronized
        shotActive = on
        shotSince = nowMs()
        if (on) log("A shot runs: the dose scale, grinder and thermometer wait to connect")
        bumpLocked()
    }

    /**
     * Run one link attempt [block] once [request] may have the radio, and give
     * the radio back after. If the attempt fails or is cancelled after it
     * started, [release] closes what it left open, bounded and before the
     * slot is handed on; an attempt cancelled while it only waited closes
     * nothing. Throws [DeviceNotSeenException] when a sighted attempt's
     * device never advertised, and [BleLinkException] when the attempt
     * overran its cap.
     */
    suspend fun <T> admit(request: LinkRequest, release: suspend () -> Unit = {}, block: suspend () -> T): T {
        val admission = request.admission
        if (admission is Admission.Pending) return admitPending(request, release, block)
        val w = synchronized(lock) {
            Waiter(request, seq++, nowMs()).also {
                waiting += it
                markScanLocked(it, scanRunning.value && pausedAt == null, it.downSince)
                bumpLocked()
            }
        }
        // A sighted attempt keeps the scan running while it waits.
        val scanning = if (admission is Admission.Sighted) {
            scope.launch(start = CoroutineStart.UNDISPATCHED) { keepScanning() }
        } else {
            null
        }
        val settle = try {
            awaitSlot(w)
        } catch (t: Throwable) {
            synchronized(lock) {
                waiting -= w
                resumeScanIfIdleLocked(nowMs())
                bumpLocked()
            }
            throw t
        } finally {
            scanning?.cancel()
        }
        var started = false
        try {
            if (settle > 0) delay(settle)
            started = true
            val cap = (admission as? Admission.Direct)?.capMs ?: attemptMs
            val done = withTimeoutOrNull(cap) { Result(withContext(AdmittedLink(request.role)) { block() }) }
            return done?.value ?: throw BleLinkException("${request.address} did not connect within ${cap / 1000.0}s")
        } catch (t: Throwable) {
            // Still holding the slot: the next device connects only once this
            // one's link is closed.
            if (started) closeLink(request, release)
            throw t
        } finally {
            synchronized(lock) {
                if (holder === w) holder = null
                resumeScanIfIdleLocked(nowMs())
                bumpLocked()
            }
        }
    }

    private class Result<T>(val value: T)

    /** [release], bounded and never cancelled half-way. */
    private suspend fun closeLink(request: LinkRequest, release: suspend () -> Unit) {
        withContext(NonCancellable) {
            withTimeoutOrNull(releaseCapMs) { runCatching { release() } }
                ?: log("${request.address}: closing the link took over ${releaseCapMs / 1000}s")
        }
    }

    /**
     * The OS's background connect: outside the slot (it waits on the
     * controller's accept list, not the initiator). One that fails or is
     * cancelled (Cancel, the user's Retry) closes its link by [release]: a
     * pending GATT left open would be rejoined, stalled, by the next connect.
     * For the dose scale, the grinder and the thermometer it never runs during a shot:
     * withdrawn when one starts (its link closed the same way), armed again
     * when it ends.
     */
    private suspend fun <T> admitPending(request: LinkRequest, release: suspend () -> Unit, block: suspend () -> T): T {
        val role = request.role
        try {
            if (!role.waitsDuringShot) return withContext(AdmittedLink(role)) { block() }
            while (true) {
                awaitShotHold(held = false, role)
                var withdrawn = false
                val done = coroutineScope {
                    val attempt = async { withContext(AdmittedLink(role)) { block() } }
                    val watcher = launch {
                        awaitShotHold(held = true, role)
                        withdrawn = true
                        attempt.cancel()
                    }
                    try {
                        Result(attempt.await())
                    } catch (c: CancellationException) {
                        if (!withdrawn) throw c
                        null
                    } finally {
                        watcher.cancel()
                    }
                }
                if (done != null) return done.value
                log("A shot started: the ${role.name.lowercase()} background connect waits for it to end")
                closeLink(request, release)
            }
        } catch (t: Throwable) {
            closeLink(request, release)
            throw t
        }
    }

    /** Until [role] is (or isn't) held back by a shot; wakes at the hold's end. */
    private suspend fun awaitShotHold(held: Boolean, role: LinkRole) {
        while (true) {
            val seen = changes.value
            val left = synchronized(lock) {
                val now = nowMs()
                if (shotHeldLocked(now, role) == held) return
                if (shotActive) shotSince + SHOT_HOLD_MAX_MS - now else null
            }
            waitForChange(seen, left)
        }
    }

    /** Wait until [w] holds the slot; returns how long to let the paused scan settle. */
    private suspend fun awaitSlot(w: Waiter): Long {
        val sighted = w.request.admission as? Admission.Sighted
        while (true) {
            val seen = changes.value
            val wake: Long? = synchronized(lock) {
                val now = nowMs()
                if (holder == null && bestLocked(now) === w) {
                    holder = w
                    waiting -= w
                    val pausedSince = pausedAt
                    val settle = when {
                        // Back to back: the scan has been stopped for a while.
                        pausedSince != null -> (pauseMs - (now - pausedSince)).coerceAtLeast(0)
                        scanRunning.value -> pauseMs
                        else -> 0L
                    }
                    if (pausedSince == null) {
                        pausedAt = now
                        // The others' scan clocks stop with the scan.
                        for (o in waiting) markScanLocked(o, false, now)
                    }
                    _scanPaused.value = true
                    updateSpeedLocked()
                    return settle
                }
                // Nobody who can go: the scan must run.
                resumeScanIfIdleLocked(now)
                val timers = mutableListOf<Long>()
                if (sighted != null && !freshLocked(w, now)) {
                    val left = when {
                        // Counted only while the physical scan runs.
                        w.scanningSince != null -> sighted.waitMs - w.scanned(now)
                        // The scan should run but doesn't (the start budget,
                        // the adapter): bounded by the scan start's own wait.
                        pausedAt == null -> startWaitMs - (now - w.downSince)
                        // Paused for another device's connect: not counted.
                        else -> null
                    }
                    if (left != null) {
                        if (left <= 0) throw DeviceNotSeenException(w.request.address, sighted.waitMs)
                        timers += left
                    }
                }
                if (shotHeldLocked(now, w.request.role)) timers += shotSince + SHOT_HOLD_MAX_MS - now
                timers.minOrNull()
            }
            waitForChange(seen, wake)
        }
    }

    private suspend fun waitForChange(seen: Long, timeoutMs: Long?) {
        if (timeoutMs == null) {
            changes.first { it != seen }
        } else {
            withTimeoutOrNull(timeoutMs.coerceAtLeast(1)) { changes.first { it != seen } }
        }
    }

    private fun markScanLocked(w: Waiter, up: Boolean, now: Long) {
        val since = w.scanningSince
        if (up && since == null) {
            w.scanningSince = now
        } else if (!up && since != null) {
            w.scannedMs += now - since
            w.scanningSince = null
            w.downSince = now
        }
    }

    private fun shotHeldLocked(now: Long, role: LinkRole): Boolean =
        // Capped, so a shot whose end never arrived can't hold them for good.
        shotActive && role.waitsDuringShot && now - shotSince < SHOT_HOLD_MAX_MS

    /** Seen within [freshMs] of now: an advertisement from before a pause
     *  ages like any other, so a device that went back to sleep while
     *  another connected doesn't get the radio. */
    private fun freshLocked(w: Waiter, now: Long): Boolean {
        val at = lastSeen[w.key] ?: return false
        return now - at <= freshMs
    }

    private fun eligibleLocked(w: Waiter, now: Long): Boolean {
        if (shotHeldLocked(now, w.request.role)) return false
        return w.request.admission !is Admission.Sighted || freshLocked(w, now)
    }

    /** The one who goes next: the DE1 first among those who can go, then by
     *  role; a kick first within a role; else first come. */
    private fun bestLocked(now: Long): Waiter? = waiting
        .filter { eligibleLocked(it, now) }
        .minWithOrNull(compareBy<Waiter>({ it.request.role.rank }, { if (it.request.urgent) 0 else 1 }, { it.seq }))

    /** No holder and no one who can go now: let the scan run again. */
    private fun resumeScanIfIdleLocked(now: Long) {
        if (holder != null || bestLocked(now) != null) return
        val pausedSince = pausedAt
        if (pausedSince == null && !_scanPaused.value) return
        // The time paused for others doesn't count as the scan failing to
        // start; a scan still up counts again from now.
        if (pausedSince != null) {
            for (w in waiting) {
                w.downSince = now
                markScanLocked(w, scanRunning.value, now)
            }
        }
        pausedAt = null
        _scanPaused.value = false
        updateSpeedLocked()
    }

    /** Drop sightings past the freshness window, except those an attempt
     *  waits on. */
    private fun evictStaleLocked(now: Long) {
        val stale = lastSeen.filter { (k, at) -> now - at > freshMs && waiting.none { it.key == k } }.keys
        for (k in stale) {
            lastSeen.remove(k)
            lastPayload.remove(k)
        }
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

        /** The user's Retry, and a remembered scale's fallback when it isn't
         *  seen: one direct connect, capped like Decenza's foreground scale
         *  connect (kScaleDirectConnectAbortMs). */
        const val USER_RETRY_MS = 4_000L

        /** The longest a failed attempt's link close may hold the slot. */
        const val RELEASE_CAP_MS = 5_000L

        /** The longest a shot holds the dose scale, grinder and thermometer back. */
        const val SHOT_HOLD_MAX_MS = 3 * 60_000L

        /** How long a sighted attempt looks for its device. */
        const val SIGHTING_WAIT_MS = 12_000L
    }
}
