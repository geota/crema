package coffee.crema.mqtt

import coffee.crema.core.HeadlessOutcome
import coffee.crema.core.HeadlessResult
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull
import java.util.concurrent.atomic.AtomicBoolean

/** The core's one-way power asks, as [MqttPower] uses them (the bridge in the app). */
internal interface MqttPowerCore {
    /** `headless_wake`: a write only to a DE1 still asleep. */
    fun wake(nowMs: Long): HeadlessResult

    /** A guarded `headless_sleep` ask: writes nothing until [admitSleep]. */
    fun askSleep(nowMs: Long): HeadlessResult

    fun admitSleep(intent: UInt, token: String, nowMs: Long): HeadlessResult

    /** The prepared sleep's acceptance at transport entry. */
    fun acceptSleep(token: String, nowMs: Long): Boolean

    /** Withdraw [intent]: nothing of it goes out after. */
    fun cancel(intent: UInt)
}

/**
 * A hub's MQTT power command (#827): the spec's "Checked again at the write"
 * and "Dropped when commands stop", the Android twin of the web's `hubPower`.
 *
 * - Only through the core's one-way asks, never the LAN remote's Wake or
 *   Sleep (Stop's write), so a shot started since the parse is never stopped.
 * - Immediate or nothing: an ask the core holds (not ready, busy, a profile
 *   upload) is withdrawn and refused, so nothing from MQTT waits in the core
 *   to go out later, after commands went off or the link dropped.
 * - At the write's turn on the GATT lane, it goes only if the command is
 *   still authorized (commands on, the same broker session) and the BLE
 *   manager's own latest state, ahead of the core's, still says asleep
 *   (wake) or resting (sleep).
 * - Once written or dropped, its intent is withdrawn.
 */
internal class MqttPower(
    private val core: MqttPowerCore,
    /**
     * Apply a core output on the lane: [guard] is asked as its machine-state
     * write leaves the queue, and [written] told once whether it went out.
     */
    private val deliver: (output: String, guard: () -> Boolean, written: (Boolean) -> Unit) -> Unit,
    /** Apply a core output that writes nothing for the hub. */
    private val apply: (output: String) -> Unit,
    /** The DE1 state byte this link heard last ([coffee.crema.ble.De1BleManager.latestStateByte]). */
    private val latestState: () -> Int?,
    private val now: () -> Long,
    /**
     * A sleep is accepted and about to be written: a deliberate one, so the
     * DE1's Sleep report doesn't raise the screensaver. Told before the write,
     * so that report can't come first.
     */
    private val sleepAccepted: () -> Unit,
    private val writeWaitMs: Long = WRITE_WAIT_MS,
) {
    private var tokens = 0L

    /** Null when it went out (or the DE1 already was so), else why not. */
    suspend fun run(wake: Boolean, authorized: () -> Boolean): String? {
        if (!authorized()) return mqttLink.commandsOff
        return if (wake) wake(authorized) else sleep(authorized)
    }

    private suspend fun wake(authorized: () -> Boolean): String? {
        val asked = core.wake(now())
        val intent = asked.intent
        refusal(asked, wake = true)?.let { why ->
            intent?.let(core::cancel)
            apply(asked.output)
            return why
        }
        if (asked.outcome == HeadlessOutcome.ALREADY_THERE) {
            apply(asked.output)
            return null
        }
        val written = write(asked.output, WAKE_FROM, authorized, accept = null)
        intent?.let(core::cancel)
        return if (written) null else "The DE1 changed before the wake went out"
    }

    private suspend fun sleep(authorized: () -> Boolean): String? {
        val asked = core.askSleep(now())
        val intent = asked.intent
        if (asked.outcome == HeadlessOutcome.ALREADY_THERE) {
            apply(asked.output)
            return null
        }
        if (intent == null || asked.outcome == HeadlessOutcome.READ_ONLY || asked.outcome == HeadlessOutcome.GONE ||
            asked.outcome == HeadlessOutcome.FIRMWARE_UPDATE
        ) {
            intent?.let(core::cancel)
            apply(asked.output)
            return refusal(asked, wake = false) ?: mqttLink.busy
        }
        if (!authorized()) {
            core.cancel(intent)
            return mqttLink.commandsOff
        }
        val token = "mqtt-${++tokens}"
        val admitted = core.admitSleep(intent, token, now())
        refusal(admitted, wake = false)?.let { why ->
            core.cancel(intent)
            apply(admitted.output)
            return why
        }
        if (admitted.outcome == HeadlessOutcome.ALREADY_THERE) {
            apply(admitted.output)
            return null
        }
        val written = write(admitted.output, SLEEP_FROM, authorized) {
            core.acceptSleep(token, now()).also { if (it) sleepAccepted() }
        }
        core.cancel(intent)
        return if (written) null else "The DE1 got busy before the sleep went out"
    }

    /** Why [answer] isn't going out, or null when it is ([HeadlessOutcome.SENT]) or already so. */
    private fun refusal(answer: HeadlessResult, wake: Boolean): String? = when (answer.outcome) {
        HeadlessOutcome.SENT, HeadlessOutcome.ALREADY_THERE -> null
        HeadlessOutcome.READ_ONLY -> "This device doesn't control the DE1"
        HeadlessOutcome.GONE -> "Another power request replaced it"
        HeadlessOutcome.FIRMWARE_UPDATE -> "The DE1 is updating its firmware"
        HeadlessOutcome.NOT_READY, HeadlessOutcome.BUSY -> if (wake) "The DE1 isn't ready for a wake" else mqttLink.busy
    }

    /**
     * Deliver [output] and wait until its machine-state write went out or was
     * dropped. Asked at the write's turn: still authorized, the caller still
     * waiting, the latest state in [from], and [accept] (a prepared sleep's
     * own acceptance) last.
     */
    private suspend fun write(output: String, from: Set<Int>, authorized: () -> Boolean, accept: (() -> Boolean)?): Boolean {
        val result = CompletableDeferred<Boolean>()
        val waiting = AtomicBoolean(true)
        val guard = {
            waiting.get() && authorized() && latestState() in from && (accept?.invoke() ?: true)
        }
        deliver(output, guard) { result.complete(it) }
        val written = withTimeoutOrNull(writeWaitMs) { result.await() }
        // Gave up: a write still queued is dropped at its turn.
        waiting.set(false)
        return written == true
    }

    companion object {
        /** Sleep, GoingToSleep: a wake goes only to these. */
        val WAKE_FROM = setOf(0x00, 0x01)

        /** Idle, SchedIdle: a sleep goes only to these, as on web. */
        val SLEEP_FROM = setOf(0x02, 0x15)

        /** How long a write may wait in the queue (behind a profile upload) before it is dropped. */
        const val WRITE_WAIT_MS = 10_000L
    }
}
