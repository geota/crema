package coffee.crema.ble

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.job
import kotlinx.coroutines.withContext
import java.util.UUID
import kotlin.coroutines.AbstractCoroutineContextElement
import kotlin.coroutines.CoroutineContext

/**
 * Crema's own abstraction over a BLE central stack.
 *
 * The Crema app talks to exactly two devices — a DE1 espresso machine and a
 * Bookoo scale — over a small, well-understood slice of GATT: an unfiltered
 * scan with a name-prefix match, a single connection per device, a handful of
 * notify characteristics, and the occasional command write. [BleTransport]
 * captures *that* slice and nothing more. It is deliberately not a general
 * BLE facade.
 *
 * ## Why a wrapper
 *
 * The implementation ([NordicBleTransport]) is built on the Nordic
 * Kotlin-BLE-Library, which at the time of writing is a `2.0.0-alphaNN`
 * release with an unstable API. Pinning every manager directly to Nordic
 * types would scatter alpha-API churn across the whole `ble` package. Instead
 * the Nordic surface is confined to one file; everything above it depends only
 * on the types declared here. Swapping BLE stacks — or upgrading across a
 * breaking Nordic alpha — is then a single-file change.
 *
 * ## Types, not Nordic types
 *
 * Nordic 2.0 models UUIDs as `kotlin.uuid.Uuid` and connection state as a
 * sealed `ConnectionState` hierarchy. Crema's [De1Uuids] map and the
 * core-sourced scale UUIDs the managers resolve all speak `java.util.UUID`, so
 * this interface speaks `java.util.UUID` too and exposes a flat [ConnState] enum.
 * No Nordic type crosses this boundary.
 *
 * ## Threading
 *
 * All `suspend` functions and `Flow`s here are cold and may be collected on
 * any dispatcher; the implementation hops to its own IO scope as needed. The
 * managers above keep their existing "callbacks arrive off the main thread"
 * contract — UI consumers still hop to the main thread themselves.
 */
interface BleTransport {

    /**
     * Coarse Bluetooth-adapter / connection state, flattened from whatever the
     * underlying stack models. [ConnState] intentionally has no per-step
     * granularity (discovering, subscribing, …): the managers own that finer
     * `State` machine for the UI. This is just connected-or-not plus the
     * failure case.
     */
    enum class ConnState { DISCONNECTED, CONNECTING, CONNECTED, DISCONNECTING, FAILED }

    /**
     * An opaque handle to a device the scanner matched. The managers pass it
     * straight back to [connect]; they never inspect it. Carrying [name] and
     * [address] is purely for logging — discovery and the name-match rule
     * already happened in [scan].
     */
    interface DeviceHandle {
        /** Best available advertised / cached name, for logs. */
        val name: String?

        /** The device's Bluetooth address, for logs. */
        val address: String
    }

    /**
     * One result of a [scan]: a matched device and the advertised name the
     * match rule saw. [name] is the name the scan-side predicate was given —
     * the managers forward it to `bridge.connectScale(...)`.
     */
    data class ScanMatch(
        val device: DeviceHandle,
        val name: String,
    )

    /**
     * Run an unfiltered low-latency BLE scan and emit each advertisement whose
     * resolved name satisfies [matches].
     *
     * Neither the DE1 nor the Bookoo scale reliably advertises its 128-bit
     * GATT service UUID, so a service-UUID scan filter never matches — the scan
     * is unfiltered and the predicate runs on the resolved advertised name,
     * mirroring the legacy de1app discovery rule. The returned [Flow] is cold:
     * the scan starts when collection starts and stops when collection is
     * cancelled. The same advertisement (same address) may be emitted more
     * than once; the caller decides when it has seen enough.
     */
    fun scan(matches: (name: String) -> Boolean): Flow<ScanMatch>

    /**
     * Resolve a device handle straight from a remembered Bluetooth address —
     * NO scan. Android throttles unfiltered scans to zero results while the
     * screen is off (reaprime #107), so background auto-reconnect paths (the
     * Bluetooth-on receiver) must not depend on discovery; a direct GATT
     * connect by address is never throttled. Returns `null` when the
     * transport can't mint peripherals from addresses (the LAN proxy).
     */
    fun resolveByAddress(address: String, name: String?): DeviceHandle? = null

    /**
     * Wait until [device] is seen advertising again (matched by address), up to
     * [timeoutMs], refreshing the cached peripheral handle to the freshly-seen
     * one. Returns `true` if seen, `false` on timeout.
     *
     * Used on RECONNECT: a peer that power-cycled (e.g. a power outage) comes
     * back with a fresh GATT, and Android won't reliably *direct*-connect a
     * device it hasn't just re-discovered in a scan — a blind connect to the
     * stale handle storms GATT_ERROR(133) instead (de1app documents the same
     * Android behaviour, geota/crema#65). Scanning first, then connecting to the
     * re-advertised device, is the reliable path. The default is an immediate
     * `true` for transports with no radio to scan (replay / LAN proxy), which
     * connect without discovery.
     */
    suspend fun awaitAdvertisement(device: DeviceHandle, timeoutMs: Long): Boolean = true

    /**
     * Whether this device's Bluetooth stack still holds a GATT link to
     * [device] — for any client, not just ours. A DE1 in that state never
     * advertises (one central, and it has one), so a scan-first reconnect
     * waits forever; a direct connect reuses the open link instantly. False
     * when the transport cannot tell.
     */
    fun isLinkHeldByStack(device: DeviceHandle): Boolean = false

    /**
     * Connect to [device] and discover its GATT services. Suspends until the
     * device is connected and services are resolved, or throws on failure /
     * timeout. After this returns, [observe] and [write] may be called for
     * characteristics of [service].
     */
    suspend fun connect(device: DeviceHandle)

    /**
     * [connect], calling [onLinkUp] the moment the link is up and BEFORE
     * service discovery — so a reconnect timeline can tell the GATT connect
     * apart from discovery. The default (no radio underneath: replay / LAN
     * proxy) calls it after [connect] returns.
     */
    suspend fun connect(device: DeviceHandle, onLinkUp: () -> Unit) {
        connect(device)
        onLinkUp()
    }

    /** Whether [connectWhenAvailable] is implemented (a real radio). */
    val supportsPendingConnect: Boolean get() = false

    /**
     * A long-lived PENDING connect: hand the device to the OS's background
     * connection (Android `autoConnect = true` — the controller's accept list,
     * no app scanning, not subject to the background scan throttle) and suspend
     * until it connects, then discover services like [connect]. Re-resolves a
     * fresh handle by address first (never a stale GATT client). Cancelling the
     * caller withdraws the pending connect. Throws on failure — e.g. the GATT
     * 133 a cheap stack reports — so the caller can fall back to
     * scan-then-connect. Only call when [supportsPendingConnect].
     */
    suspend fun connectWhenAvailable(device: DeviceHandle, onLinkUp: () -> Unit) {
        throw UnsupportedOperationException("pending connect not supported by this transport")
    }

    /**
     * The link [device] has now, or [BleLink.None] while it has none that is
     * up. Take it where work is first handed off and run the work in it (see
     * [BleLink]). The default is for a transport with no links to tell apart
     * (replay / LAN proxy).
     */
    fun currentLink(device: DeviceHandle): BleLink = BleLink.Always

    /** Disconnect [device] and release its GATT resources. Idempotent. */
    suspend fun disconnect(device: DeviceHandle)

    /**
     * The transport that carries a link started now: this one, or for a
     * transport that switches between radios (the LAN proxy) the one in
     * effect. A late cleanup uses it, so it can't reach a transport switched
     * in since with a handle that isn't its own.
     */
    fun boundTransport(): BleTransport = this

    /**
     * Run one link attempt — connect, discovery and notification setup —
     * once [request] may have the radio ([LinkScheduler]: one attempt at a
     * time, a sighting first, the scan paused). If the attempt fails or is
     * cancelled after it started, [release] closes what it left open before
     * the radio is handed on; one that only waited closes nothing. Throws
     * [DeviceNotSeenException] when a sighted attempt's device never
     * advertised. The default (no shared radio to schedule: replay / LAN
     * proxy) runs it at once, after [awaitAdvertisement] for a sighted one.
     */
    suspend fun <T> admit(request: LinkRequest, release: suspend () -> Unit, block: suspend () -> T): T {
        val admission = request.admission
        if (admission is Admission.Sighted && !awaitAdvertisement(request.device, admission.waitMs)) {
            throw DeviceNotSeenException(request.address, admission.waitMs)
        }
        try {
            return block()
        } catch (t: Throwable) {
            withContext(NonCancellable) { runCatching { release() } }
            throw t
        }
    }

    /** The app came to the front or left it: the scan runs fast in front,
     *  balanced behind ([LinkScheduler]). */
    fun setAppForeground(foreground: Boolean) {}

    /** A shot started or ended: the dose scale and the grinder wait to
     *  connect while one runs ([LinkScheduler]). */
    fun setShotActive(active: Boolean) {}

    /**
     * The live connection state of [device]. A [StateFlow]; safe to use for UI
     * — it is connection *state*, not a notification stream, so latest-wins is
     * correct here.
     */
    fun connectionState(device: DeviceHandle): StateFlow<ConnState>

    /**
     * Subscribe to notifications/indications from the [characteristic] of
     * [service] on [device], enabling the CCCD as a side effect of collection.
     *
     * The returned [Flow] emits one [Notification] per BLE notification, in
     * arrival order, with [Notification.atMs] stamped at delivery. The
     * implementation MUST keep this stream lossless and non-conflating: the
     * Rust core counts every ShotSample / weight sample, so no
     * `StateFlow`/latest-wins semantics and no `conflate()`. If the consumer
     * is briefly slow, samples buffer rather than drop.
     *
     * To preserve per-device ordering across characteristics, callers that
     * observe several characteristics of one device should merge them into a
     * single collected stream rather than collecting each independently.
     */
    fun observe(
        device: DeviceHandle,
        service: UUID,
        characteristic: UUID,
    ): Flow<Notification>

    /**
     * How many notifications of [characteristic] the radio has handed over
     * for [device], counted as they arrive: before the buffer of [observe],
     * so ahead of what its collector has handled. It only grows. 0 from a
     * transport that has no radio of its own.
     */
    fun delivered(device: DeviceHandle, characteristic: UUID): Long = 0L

    /**
     * The GATT service UUIDs discovered on the connected [device], lowercased —
     * or an empty list if none / not applicable. Passed to the core's
     * `connectScale` so a distinctive service can identify the scale when the
     * advertised name doesn't (Acaia generation, a rebrand, or mixed-case the
     * name filter missed). The default is empty: a transport that can't
     * enumerate services (e.g. replay) falls back to name-only identification.
     */
    fun discoveredServices(device: DeviceHandle): List<String> = emptyList()

    /**
     * The properties of [characteristic] under [service] on the connected
     * [device], as discovered at connect: empty when the service or the
     * characteristic isn't there, null when this transport can't tell (the
     * default: replay, the LAN proxy). The grinder's GATT check reads it
     * (BOOKOO §4.3: RX writable, TX notifies).
     */
    fun characteristicProperties(device: DeviceHandle, service: UUID, characteristic: UUID): Set<GattProperty>? = null

    /**
     * Best-effort connection-parameter hint: ask the OS for a HIGH-priority
     * (short-interval) link while [high], or back to BALANCED. Used to tighten
     * the DE1's sample cadence + stop-write latency during a shot (Decenza
     * boosts its links the same way). Never throws — a stack that refuses the
     * request simply stays at its current parameters — and the default is a
     * no-op for transports with no radio underneath (replay / LAN proxy).
     */
    suspend fun requestConnectionPriority(device: DeviceHandle, high: Boolean) {}

    /**
     * Best-effort: ask for the largest ATT MTU the stack allows (517), as
     * decaid's transport does right after an Android connect
     * (`universal_ble_transport.dart`, `requestMtu(517)`, 5 s timeout, failure
     * ignored) — the transport the Motto 80 decaid drivers run on. Returns the
     * negotiated MTU, or null when unknown or refused. Never throws. The
     * default (no radio underneath: replay / LAN proxy) is null.
     */
    suspend fun requestLargeMtu(device: DeviceHandle): Int? = null

    /**
     * Force a fresh CCCD enable on [characteristic] while an [observe] of it
     * is already being collected: write "disable" then "enable", both awaited
     * (de1app re-enables A009 notifications before the firmware verify,
     * `de1_comms.tcl:1095`; Decenza re-subscribes, `firmwareupdater.cpp:
     * 819-822`). A second [observe] can't do it: Nordic's `setNotifying(true)`
     * returns early while it already thinks notifications are on, and
     * cancelling a collection never disables them. Throws on failure. The
     * default is a no-op for transports with no radio underneath.
     */
    suspend fun rearmNotifications(device: DeviceHandle, service: UUID, characteristic: UUID) {}

    /**
     * Enable notifications on [characteristic] and suspend until the CCCD write
     * is acknowledged. Throws when the characteristic is missing or the write
     * fails. [observe] enables them too, but un-awaited, so its failure only
     * ended the stream: the DE1 manager awaits each subscription here and
     * fails the connect on a required one (web's connect program does the
     * same). A no-op once [observe] has them on. The default is a no-op for
     * transports with no radio underneath (replay / LAN proxy).
     */
    suspend fun enableNotifications(device: DeviceHandle, service: UUID, characteristic: UUID) {}

    /**
     * Write [data] to the [characteristic] of [service] on [device]. Suspends
     * until the write completes; throws on failure. Used for scale tare /
     * timer commands.
     *
     * [withoutResponse] forces an unacknowledged write (ATT Write Command) —
     * set from the core's `ScaleUuids.command_write_no_response` for scales
     * that leave acknowledged writes unanswered (Skale, gen-1 Acaia,
     * Timemore). `false` keeps the stack's default write type.
     */
    suspend fun write(
        device: DeviceHandle,
        service: UUID,
        characteristic: UUID,
        data: ByteArray,
        withoutResponse: Boolean = false,
    )

    /**
     * [write], and when the device acknowledged it, on the clock of
     * [Notification.atMs]. Taken once the write has returned, so on a busy
     * thread it is late, never early. Null when nothing is acknowledged: a
     * write that needs no response, or a transport that has no radio of its
     * own.
     */
    suspend fun writeStamped(device: DeviceHandle, service: UUID, characteristic: UUID, data: ByteArray): Long? {
        write(device, service, characteristic, data)
        return null
    }

    /**
     * Read the current value of [characteristic] once (a GATT read), suspending
     * until it arrives; throws on failure. Used for the connect-time seed reads
     * (firmware / machine-state / shot-settings) the DE1 answers on a direct
     * read but does NOT re-emit as a notification at connect — so subscribing
     * alone never surfaces them.
     */
    suspend fun read(
        device: DeviceHandle,
        service: UUID,
        characteristic: UUID,
    ): ByteArray

    /**
     * One characteristic-value notification.
     *
     * @property characteristic the source characteristic's UUID, so a manager
     *   observing several characteristics can route by UUID.
     * @property data the raw notification payload.
     * @property atMs an `elapsedRealtime()` millisecond timestamp captured at
     *   delivery — the same monotonic clock `CremaBridge.onNotification`
     *   expects. Captured here, not later, so a replayed capture decodes
     *   identically to the live session.
     * @property link the link it came on. A value may wait in a buffer while its
     *   link ends: who uses it drops it then ([BleLink.ended]).
     */
    data class Notification(
        val characteristic: UUID,
        val data: ByteArray,
        val atMs: Long,
        val link: BleLink = BleLink.Always,
    ) {
        override fun equals(other: Any?): Boolean {
            if (this === other) return true
            if (other !is Notification) return false
            return characteristic == other.characteristic &&
                data.contentEquals(other.data) &&
                atMs == other.atMs
        }

        override fun hashCode(): Int {
            var result = characteristic.hashCode()
            result = 31 * result + data.contentHashCode()
            result = 31 * result + atMs.hashCode()
            return result
        }
    }
}

/** A GATT characteristic property, free of the BLE library's types. */
enum class GattProperty { READ, WRITE, WRITE_WITHOUT_RESPONSE, NOTIFY, INDICATE }

/** The write type a [BleTransport.write] asks the stack for. */
enum class BleWriteType {
    /** The stack's default, chosen from the characteristic's properties. */
    DEFAULT,

    /** An unacknowledged ATT Write Command. */
    WITHOUT_RESPONSE,
}

/**
 * The write type for a write the caller flagged [withoutResponse] — the
 * single mapping every radio transport applies, kept free of the BLE
 * library's types so a JVM test pins it.
 */
internal fun writeTypeFor(withoutResponse: Boolean): BleWriteType =
    if (withoutResponse) BleWriteType.WITHOUT_RESPONSE else BleWriteType.DEFAULT

/**
 * A link that did not come up: a connect nobody answered, a service discovery
 * that timed out or lost the link. An [java.io.IOException], never a
 * cancellation, so the managers' reconnect supervisors back off and retry
 * rather than end the session (see [isOwnCancellation]).
 */
open class BleLinkException(message: String, cause: Throwable? = null) : java.io.IOException(message, cause)

/**
 * One connection to a device, from its link-up until it is lost or let go; the
 * next connect makes another. The object is the identity: compare with `===`.
 *
 * Everything sent to a device belongs to the link it had as the work was
 * submitted, and ends with it (owner, 2026-12-25). So the link travels as a
 * coroutine context element: work started with `launch(link)` stays that
 * link's through every queue, retry and wait, and the transport refuses it
 * with [LinkEndedException] once the link has ended. It never knows what kind
 * of command it carries. An operation outside any link is submitted as it
 * reaches the transport.
 */
abstract class BleLink : AbstractCoroutineContextElement(BleLink) {
    abstract val ended: Boolean

    /** It was up, and has ended: [None] never was. */
    val lost: Boolean get() = ended && this !== None

    /** Completes as the link ends, [ended] already set: cuts what runs [whileUp]. */
    internal abstract val over: Job

    /** The device had no link: what is submitted now never waits for one. */
    object None : BleLink() {
        override val ended get() = true
        override val over: Job = Job().apply { complete() }
    }

    /** For a transport with no links to tell apart. */
    object Always : BleLink() {
        override val ended get() = false
        override val over: Job = Job()
    }

    companion object Key : CoroutineContext.Key<BleLink>
}

/** The operation's link has ended. No failure of the link the device has now,
 *  and never tried again there. [mayHaveArrived]: some of it was handed to the
 *  radio, so the device may have it; else nothing was sent. */
class LinkEndedException(message: String, val mayHaveArrived: Boolean = false) : BleLinkException(message)

/** The link the caller's work on [device] was submitted on, else the one it has now. */
internal suspend fun BleTransport.linkFor(device: BleTransport.DeviceHandle): BleLink =
    currentCoroutineContext()[BleLink] ?: currentLink(device)

internal fun BleLink.checkUp(mayHaveArrived: Boolean = false) {
    if (ended) throw LinkEndedException("its connection ended", mayHaveArrived)
}

/** What [whileUp] cancels its block with. */
private class LinkGone : CancellationException("its connection ended")

/**
 * Run [block], cut short as soon as this link ends: whatever it waits for then,
 * and whatever it failed with, it throws [LinkEndedException], with
 * [mayHaveArrived] if [block] is past handing something to the radio.
 */
internal suspend fun <T> BleLink.whileUp(mayHaveArrived: Boolean = false, block: suspend () -> T): T {
    checkUp(mayHaveArrived)
    try {
        return coroutineScope {
            val job = coroutineContext.job
            val cut = over.invokeOnCompletion { job.cancel(LinkGone()) }
            try {
                block()
            } finally {
                cut.dispose()
            }
        }
    } catch (e: Exception) {
        // The caller's own cancellation stays one.
        if (!ended || (e is CancellationException && e !is LinkGone && !currentCoroutineContext().isActive)) throw e
        // A failure of its own (a timeout that then ended the link) isn't known to be unsent.
        val arrived = mayHaveArrived || ((e as? LinkEndedException)?.mayHaveArrived ?: (e !is LinkGone))
        throw LinkEndedException("its connection ended", arrived)
    }
}

/**
 * Run [block] as this link's: everything sent in it goes to this link only, and
 * it ends with the link ([whileUp]). A result that comes as the link has just
 * ended is none: it says nothing of the device now.
 */
internal suspend fun <T> BleLink.carry(block: suspend () -> T): T =
    withContext(this) { whileUp { block() } }.also { checkUp(mayHaveArrived = true) }
