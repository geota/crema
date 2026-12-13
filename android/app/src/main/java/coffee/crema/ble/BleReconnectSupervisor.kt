package coffee.crema.ble

import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive

/**
 * The shared connect → (drop → reconnect)* supervisor for the BLE device
 * managers.
 *
 * [De1BleManager.session] and [ScaleBleManager.session] were structurally
 * byte-identical — the same `while (true) establish → catch-cancellation →
 * READY → await-drop → userInitiated / autoReconnect / backoff` loop with the
 * same `finally` teardown — and their `MAX_RECONNECT_ATTEMPTS` / `backoffMs`
 * were copy-pasted (and the two `finally` blocks had already silently diverged:
 * the scale cleared its UUIDs + called `disconnectScale()`, the DE1 did not).
 * Both now delegate here, passing only their device-specific deltas, so a fix
 * to the reconnect contract lands in both at once.
 *
 * The caller still owns every piece of device state (the handle, the recorder
 * ref-count, its own `State` enum, the status sink); this only drives the
 * control flow and calls back into the deltas:
 *  - [establish] — bring the link up for one attempt; `firstConnect` is false on
 *    a reconnect. Throws on failure so the loop backs off. A
 *    cancellation of THIS session (a user disconnect / scope cancel) always
 *    propagates, never swallowed; a [CancellationException] thrown while the
 *    session is still active — a stray `TimeoutCancellationException` from a
 *    library's own connect timeout — is a failed attempt, see
 *    [isOwnCancellation].
 *  - [awaitDrop] — suspend until the link is gone (`FAILED` / `DISCONNECTED`).
 *  - [onConnected] — after a successful establish: move to READY + emit the
 *    device's ready status (and, for the DE1, fire the connect-time seed reads).
 *  - [onConnecting] — move to CONNECTING before a backoff retry.
 *  - [teardown] — the finally-block cleanup, run ONLY when the session ends on a
 *    non-user path (gave up / auto-reconnect off / a cancel that isn't
 *    `disconnect()`). A user `disconnect()` does its own teardown, guarded by
 *    [isUserInitiated].
 *
 * Status lines are templated from [label] ("DE1" / "Scale") so the two devices
 * read consistently; [logTag] tags the connect-failure warning.
 *
 * The backoff / lurk waits are interruptible through [kicker] (see
 * [ReconnectKicker]): a kick resets the ladder to the fast burst and attempts
 * immediately — the "came back to the app, reconnect now" path. [timeline]
 * records each reconnect episode (see [ReconnectTimelineRecorder]).
 */
internal suspend fun reconnectingSession(
    label: String,
    logTag: String,
    status: (String) -> Unit,
    isUserInitiated: () -> Boolean,
    isAutoReconnectEnabled: () -> Boolean,
    establish: suspend (firstConnect: Boolean) -> Unit,
    awaitDrop: suspend () -> Unit,
    onConnected: () -> Unit,
    onConnecting: () -> Unit,
    teardown: () -> Unit,
    /** Lets the owner interrupt a backoff / lurk wait ("attempt now"). */
    kicker: ReconnectKicker = ReconnectKicker(nowMs = { System.nanoTime() / 1_000_000 }),
    /** Optional per-episode timeline recording, keyed by [label]. */
    timeline: ReconnectTimelineRecorder? = null,
    /** The owner marks [ReconnectPhase.POST_CONNECT] after READY (DE1 seed reads). */
    expectPostConnect: Boolean = false,
    /** The lurk tier's behaviour, re-read every round (see [LurkPolicy]). */
    lurkPolicy: () -> LurkPolicy = { LurkPolicy.SCAN_INTERVAL },
    /**
     * A long-lived pending connect + discovery + subscribe (the
     * [LurkPolicy.PENDING_CONNECT] round). Null = not available; the lurk
     * then falls back to [LurkPolicy.SCAN_INTERVAL].
     */
    establishPending: (suspend () -> Unit)? = null,
) {
    var attempt = 0
    var everConnected = false
    var lurking = false
    // Set only when the loop ends on its own (auto-reconnect off). A cancel —
    // the user's disconnect() or a replacement connect() — leaves the open
    // timeline to whoever cancelled (disconnect() closes it as CANCELLED; a
    // replacement's own trigger supersedes it).
    var endedOnItsOwn = false
    // The next attempt is a pending connect rather than a scan / direct one.
    var pendingNext = false
    try {
        while (true) {
            var kickedDuringPending: ReconnectTrigger? = null
            var abortedBy: ReconnectTrigger? = null
            var pendingFailed = false
            val connected = if (pendingNext) {
                pendingNext = false
                timeline?.attemptStarted(label)
                timeline?.mark(label, ReconnectPhase.PENDING)
                try {
                    when (val r = kicker.raceKick { establishPending!!() }) {
                        is ReconnectKicker.Race.Done -> true
                        is ReconnectKicker.Race.Kicked -> {
                            kickedDuringPending = r.trigger
                            false
                        }
                    }
                } catch (c: CancellationException) {
                    if (isOwnCancellation()) throw c
                    Log.w(logTag, "$label pending connect failed", c)
                    status("$label background reconnect failed (${c.message}) — scanning instead")
                    timeline?.attemptFailed(label, c.message)
                    pendingFailed = true
                    false
                } catch (e: Exception) {
                    Log.w(logTag, "$label pending connect failed", e)
                    status("$label background reconnect failed (${e.message}) — scanning instead")
                    timeline?.attemptFailed(label, e.message)
                    pendingFailed = true
                    false
                }
            } else {
                kicker.enter(ReconnectKicker.Phase.ATTEMPTING)
                timeline?.attemptStarted(label)
                try {
                    // A user's "Retry now" abandons this attempt for a fresh one.
                    when (val r = kicker.raceAbort { establish(!everConnected) }) {
                        is ReconnectKicker.Race.Done -> true
                        is ReconnectKicker.Race.Kicked -> {
                            abortedBy = r.trigger
                            false
                        }
                    }
                } catch (c: CancellationException) {
                    // Never swallow this session's own cancellation (disconnect /
                    // onCleared); anything else is a failed attempt.
                    if (isOwnCancellation()) throw c
                    Log.w(logTag, "$label connect timed out", c)
                    status("$label connection failed: ${c.message ?: "timed out"}")
                    timeline?.attemptFailed(label, c.message ?: "timed out")
                    false
                } catch (e: Exception) {
                    Log.w(logTag, "$label connect failed", e)
                    status("$label connection failed: ${e.message}")
                    timeline?.attemptFailed(label, e.message)
                    false
                }
            }

            if (connected) {
                everConnected = true
                attempt = 0
                lurking = false
                kicker.enter(ReconnectKicker.Phase.CONNECTED)
                timeline?.ready(label, expectPostConnect)
                onConnected()
                // Suspend until the link drops. The caller's StateFlow.first()
                // checks the current value first, so a drop during the tiny
                // post-establish gap is not missed.
                awaitDrop()
                if (isUserInitiated()) return
                if (!isAutoReconnectEnabled()) {
                    status("$label disconnected")
                    endedOnItsOwn = true
                    break
                }
                timeline?.begin(label, ReconnectTrigger.DROP)
                status("$label connection lost — reconnecting…")
            } else {
                if (isUserInitiated()) return
                // The user asked for a fresh attempt: start it now, whatever
                // the auto-reconnect setting (they are the one retrying).
                if (abortedBy != null) {
                    attempt = 0
                    lurking = false
                    timeline?.begin(label, abortedBy)
                    status("Retrying $label now (${abortedBy.label})…")
                    continue
                }
                if (!isAutoReconnectEnabled()) {
                    endedOnItsOwn = true
                    break
                }
            }

            // A kick withdrew the pending connect: take the fast path now.
            if (kickedDuringPending != null) {
                attempt = 0
                lurking = false
                timeline?.begin(label, kickedDuringPending)
                status("Retrying $label now (${kickedDuringPending.label})…")
                continue
            }

            // A kick that landed while the attempt above was running couldn't
            // start a second, concurrent attempt — it asked for the fast burst
            // back instead. A failed pending connect (GATT 133, or a stack that
            // can't autoConnect a device it hasn't seen lately) does the same:
            // fall back to scan-then-connect with the normal backoff.
            if (kicker.takeResetRequest() != null || pendingFailed) {
                attempt = 0
                lurking = false
            }

            // The wait before the next attempt (a block, so a kick can `break`).
            run wait@{
                // Clamped so days of slow retries can't overflow the counter
                // (Decenza clamps its ladder counter the same way).
                attempt = (attempt + 1).coerceAtMost(MAX_RECONNECT_ATTEMPTS + 1)
                var idleRound = false
                val waitMs = if (attempt > MAX_RECONNECT_ATTEMPTS) {
                    // The fast burst is exhausted — drop to a persistent slow tier
                    // instead of stranding an armed device (de1app retries forever;
                    // Decenza's ladders end in a 60 s / 5 min forever-tier). The
                    // device coming back in range / powering on reconnects without
                    // a user tap; a user disconnect or auto-reconnect OFF still
                    // exits above. Announced once — the quiet retries don't spam
                    // the status line every cycle.
                    if (!lurking) {
                        lurking = true
                        status("$label not found — retrying quietly in the background")
                    }
                    when (lurkPolicy()) {
                        LurkPolicy.PENDING_CONNECT -> if (establishPending != null) {
                            pendingNext = true
                            null
                        } else {
                            LURK_INTERVAL_MS
                        }
                        LurkPolicy.IDLE_UNTIL_KICK -> {
                            idleRound = true
                            IDLE_SAFETY_MS
                        }
                        LurkPolicy.SCAN_INTERVAL -> LURK_INTERVAL_MS
                    }
                } else {
                    status("Reconnecting to $label (attempt $attempt of $MAX_RECONNECT_ATTEMPTS)…")
                    backoffMs(attempt)
                }
                onConnecting()
                if (waitMs == null) return@wait // a pending connect: no wait, it IS the wait
                timeline?.mark(label, if (idleRound) ReconnectPhase.IDLE else ReconnectPhase.BACKOFF)
                // The wait is interruptible: a kick (the app coming back to the
                // foreground, "Retry now", Bluetooth on, presence) ends it early
                // and resets the ladder to the fast burst — attempt now, then
                // 500 ms, 1 s, … rather than resuming a 60 s lurk.
                val kickedBy = kicker.awaitKickOrTimeout(waitMs)
                if (kickedBy != null) {
                    attempt = 0
                    lurking = false
                    timeline?.begin(label, kickedBy)
                    status("Retrying $label now (${kickedBy.label})…")
                }
                // Otherwise the wait elapsed — including the idle tier's safety
                // interval: one scan-then-connect then, in case the presence
                // signal is misbehaving (it must never strand the device).
            }
        }
    } finally {
        kicker.enter(ReconnectKicker.Phase.IDLE)
        if (endedOnItsOwn) timeline?.end(label, ReconnectOutcome.ABANDONED)
        if (!isUserInitiated()) teardown()
    }
}

/**
 * Whether a [CancellationException] caught in the session is the session's own
 * cancellation (a user disconnect, a replacing connect, the scope going away)
 * rather than a stray one thrown at it.
 *
 * A `TimeoutCancellationException` from a timeout that is not ours — Nordic's
 * `ConnectionOptions.Direct(timeout)` throws one when an absent device never
 * answers — is a `CancellationException` too. Rethrowing it used to end the
 * whole session silently on the first connect that timed out: no backoff, no
 * lurk, no log, the device never retried until the app came back to the
 * foreground (owner report 2026-12-11, two Bookoo scales). The coroutine is
 * still active then, so it counts as a failed attempt instead — the same rule
 * as [asDe1WriteFailure].
 */
internal suspend fun isOwnCancellation(): Boolean = !currentCoroutineContext().isActive

/** Fast-burst reconnect attempts after an unexpected drop (~web's 8), before
 *  the persistent slow tier takes over. */
internal const val MAX_RECONNECT_ATTEMPTS = 8

/** Cadence of the persistent slow tier — Decenza's scale ladder ends in the
 *  same 60 s forever-tier (its DE1 uses 5 min; a single shared value keeps
 *  this supervisor device-agnostic, and a pending direct connect between
 *  tries is cheap — it's the same background-scan mechanism as autoConnect). */
internal const val LURK_INTERVAL_MS = 60_000L

/**
 * Exponential backoff: 500 ms doubling, capped at 30 s (mirrors the web).
 * [ReconnectingClientLink] keeps its own tighter 5 s cap, intentionally.
 */
internal fun backoffMs(attempt: Int): Long =
    (500L shl (attempt - 1).coerceIn(0, 10)).coerceAtMost(30_000L)
