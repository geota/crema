package coffee.crema.ble

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.util.Log
import androidx.core.content.ContextCompat
import coffee.crema.headless.LegStart
import coffee.crema.headless.WindowView

/**
 * Decides when the [De1ConnectionService] keep-alive runs (geota/crema#65).
 *
 * The service runs only when ALL of these hold:
 *  - [setEnabled] — the user's "keep connected while the screen is off" setting
 *    is effectively on (form-factor default: tablet on / phone off, overridable);
 *  - [setDe1Active] — a DE1 connection is live or being pursued, so there is
 *    something to keep alive; and
 *  - the device is on external power — a battery device is never drained and
 *    never shows the notification unless it's charging (the "on when connected
 *    to a power source" behaviour).
 *
 * A foreground service may only be STARTED from the foreground on Android 12+, so
 * a start is deferred until [setForeground]`(true)`; a stop is allowed any time.
 * In the target case the app starts the service while its screensaver is up
 * (screen on ⇒ foreground) and it then survives the screen turning off. Power
 * changes are tracked live via ACTION_POWER_CONNECTED / _DISCONNECTED, so
 * unplugging tears the service down even while backgrounded.
 *
 * A headless window (session-holder deep dive §7.3, #821) adds its own leg,
 * [startHeadlessLeg]: like the firmware leg it ignores the setting and the
 * charging gate, and it may start from the background because the window's
 * caller holds an exemption, consumed in the same call. The notification
 * shows, in order of precedence, the firmware flash, the window, the
 * keep-alive; its text changes in place, never by a restart.
 *
 * The wake lock ([WakeHold]) is untimed only for a firmware flash. The
 * window's is timed to its deadline; the charging keep-alive's to
 * [setKeepAliveLockUntil] ([KeepAliveLock], B1-wakelock), and none at all
 * while that says so. With both legs, the later deadline. Recomputed on every
 * leg change.
 *
 * Single-threaded: every mutator is called on the main thread from
 * `MainViewModel`, and the power receiver is delivered on the main thread too.
 */
class BackgroundConnectionController(
    private val context: Context,
    /** The service seam — the real [De1ConnectionService] by default; a fake in tests. */
    private val service: KeepAliveService = AndroidKeepAliveService(context),
    /** Whether the session starts with the activity in front: false for a
     *  headless start (session-holder deep dive §7.2). */
    foreground: Boolean = true,
) {

    private var enabled = false
    private var de1Active = false
    private var brewSessionActive = false
    private var firmwareFlashActive = false
    private var headlessActive = false

    /** A window's start holds an exemption from the background-start ban,
     *  for the length of [startHeadlessLeg] only. */
    private var exemptStart = false

    /** The running window's notification content and its wake-lock end
     *  (monotonic ms). */
    private var windowView: WindowView? = null
    private var windowLockUntil: Long? = null

    /** The charging keep-alive's wake-lock end (monotonic ms); null: none. */
    private var keepAliveLockUntil: Long? = null

    /** A recipe run's wake-lock end (monotonic ms) while its leg holds; null: none. */
    private var brewLockUntil: Long? = null

    /** The window's answer when the service reaches the foreground, or can't. */
    var onServiceForeground: (Boolean) -> Unit = {}
    private var foreground = foreground
    private var backgroundStartAllowed = false
    private var plugged = isPluggedIn(context)
    private var running = false

    private val powerReceiver = object : BroadcastReceiver() {
        override fun onReceive(ctx: Context?, intent: Intent?) {
            onPowerChanged(
                when (intent?.action) {
                    Intent.ACTION_POWER_CONNECTED -> true
                    Intent.ACTION_POWER_DISCONNECTED -> false
                    else -> plugged
                },
            )
        }
    }

    /** External power came or went (the receiver above; tests call it directly). */
    internal fun onPowerChanged(value: Boolean) {
        plugged = value
        reconcile()
    }

    /** Register the power-state watcher and evaluate once. */
    fun start() {
        ContextCompat.registerReceiver(
            context,
            powerReceiver,
            IntentFilter().apply {
                addAction(Intent.ACTION_POWER_CONNECTED)
                addAction(Intent.ACTION_POWER_DISCONNECTED)
            },
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        plugged = isPluggedIn(context)
        reconcile()
    }

    /** Unregister and ensure the service is stopped — from `onCleared`. */
    fun close() {
        runCatching { context.unregisterReceiver(powerReceiver) }
        service.onForeground = null
        stopService()
    }

    fun setEnabled(value: Boolean) {
        if (enabled != value) { enabled = value; reconcile() }
    }

    fun setDe1Active(value: Boolean) {
        if (de1Active != value) { de1Active = value; reconcile() }
    }

    /**
     * A guided brew session is live (issue #10) — the scale link is the
     * session's telemetry, so it gets the same keep-alive treatment as a
     * DE1 connection: a backgrounded phone must not drop the scale
     * mid-pourover. Unlike the DE1 leg this is NOT gated on the user's
     * keep-connected setting — a running session is explicit intent —
     * but the charging gate still applies (never drain a battery
     * device from the background).
     */
    fun setBrewSessionActive(value: Boolean) {
        if (brewSessionActive != value) { brewSessionActive = value; reconcile() }
    }

    /**
     * A recipe run's wake lock (session-holder deep dive §7.8): while its leg
     * ([setBrewSessionActive], `RunHolds.keep_alive`) holds, timed to [until]
     * (monotonic ms) like the headless window's, so a run the core times out
     * can't hold the CPU; null: none. Applied in place.
     */
    /** Tests: the run's leg and its wake-lock end. */
    @androidx.annotation.VisibleForTesting
    internal val brewSessionForTest: Pair<Boolean, Long?> get() = brewSessionActive to brewLockUntil

    fun setBrewSessionLockUntil(until: Long?) {
        if (brewLockUntil == until) return
        brewLockUntil = until
        if (running) pushMode()
    }

    /**
     * A DE1 firmware flash is running (≈15–25 min). Like a brew session it is
     * explicit intent, so it ignores the keep-connected setting — and unlike
     * every other leg it also ignores the charging gate: the flash's own
     * precondition already required charging or ≥ 50 % battery, and losing
     * the process mid-flash wastes the upload. The notification says so.
     */
    fun setFirmwareFlashActive(value: Boolean) {
        if (firmwareFlashActive != value) {
            firmwareFlashActive = value
            // Switch a running service's notification text IN PLACE. Never by
            // restarting it: a flash ends 15–25 min in, often with the app in
            // the background, where a second startForegroundService is refused
            // and the failure path used to forget a service that was still
            // running with its wake lock (cohort review 2026-10-25, P2-2).
            if (running) pushMode()
            reconcile()
        }
    }

    /**
     * A headless window's leg on. The caller holds a background-start
     * exemption (an exact alarm, a widget tap), used here and nowhere else:
     * the start happens inside this call. Returns whether the service is
     * already in the foreground, started (the answer comes on
     * [onServiceForeground]) or refused.
     */
    fun startHeadlessLeg(): LegStart {
        headlessActive = true
        service.onForeground = ::onForegroundAnswer
        exemptStart = true
        try {
            if (running) pushMode() else reconcile()
        } finally {
            exemptStart = false
        }
        return when {
            !running -> LegStart.Refused
            service.inForeground -> LegStart.Running
            else -> LegStart.Pending
        }
    }

    /** The headless window's leg off. */
    fun stopHeadlessLeg() {
        if (!headlessActive) return
        headlessActive = false
        windowView = null
        windowLockUntil = null
        if (running) pushMode()
        reconcile()
    }

    /** The window's notification content and wake-lock end, in place. */
    fun showWindow(view: WindowView?, lockUntil: Long?) {
        windowView = view
        windowLockUntil = lockUntil
        if (running) pushMode()
    }

    /** Whether the activity is in front, as last told. */
    val isForeground: Boolean get() = foreground

    fun setForeground(value: Boolean) {
        if (foreground != value) { foreground = value; reconcile() }
    }

    /**
     * A companion-device association exists (and the manifest declares
     * `REQUEST_COMPANION_START_FOREGROUND_SERVICES_FROM_BACKGROUND`): Android
     * then exempts the app from the Android 12 background-FGS-start ban, so
     * the keep-alive may start from the background too — still only when its
     * own gates (setting / brew session, DE1 active, charging) hold.
     */
    fun setBackgroundStartAllowed(value: Boolean) {
        if (backgroundStartAllowed != value) { backgroundStartAllowed = value; reconcile() }
    }

    /** A companion device appeared: start the keep-alive now if it is wanted. */
    fun onCompanionPresence() = reconcile()

    /**
     * When the charging keep-alive's wake lock ends (monotonic ms, from
     * [KeepAliveLock]); null: it holds none. Applied in place.
     */
    fun setKeepAliveLockUntil(until: Long?) {
        if (keepAliveLockUntil == until) return
        keepAliveLockUntil = until
        if (running) pushMode()
    }

    /** The keep-alive's own legs (setting, brew session) under the charging gate. */
    private val chargingLegs: Boolean
        get() = ((enabled && de1Active) || brewSessionActive) && plugged

    private fun reconcile() {
        val desired = firmwareFlashActive || headlessActive || chargingLegs
        val wasRunning = running
        when {
            // Foreground-only start (Android 12+ background-start restriction) —
            // unless a companion association or a window's exemption allows a
            // background start; in the target case the app is foreground on its
            // screensaver.
            desired && !running && !answeringRefusal && (foreground || backgroundStartAllowed || exemptStart) -> startService()
            !desired && running -> stopService()
        }
        // A leg came or went on a running service: its wake lock may change.
        if (running && wasRunning) pushMode()
    }

    /** What the service shows and how it holds the wake lock now. */
    internal fun mode(): ServiceMode {
        val window = windowView.takeIf { headlessActive }
        val lock = when {
            firmwareFlashActive -> WakeHold.Untimed
            // A window not yet shown has no deadline; it shows one at once.
            headlessActive && windowLockUntil == null -> WakeHold.Untimed
            else -> listOfNotNull(
                windowLockUntil.takeIf { headlessActive },
                keepAliveLockUntil.takeIf { chargingLegs },
                brewLockUntil.takeIf { brewSessionActive && plugged },
            ).maxOrNull()?.let(WakeHold::Until) ?: WakeHold.None
        }
        return ServiceMode(firmware = firmwareFlashActive, window = window, wakeLock = lock)
    }

    /** The mode last sent to a running service. */
    private var shownMode: ServiceMode? = null

    /** Send the mode to the running service if it changed. */
    private fun pushMode() {
        val next = mode()
        if (next == shownMode) return
        shownMode = next
        service.update(next)
    }

    /** Inside a refused start's answer: nothing starts the service again. */
    private var answeringRefusal = false

    /**
     * The service's answer for a start, for every start (a window's or the
     * charging keep-alive's): a refused startForeground() means no service
     * runs, so nothing is tracked as running (#968). Not restarted from here,
     * nor from anything the answer sets off (the window ending drops its leg,
     * which reconciles): the refused instance finishes its teardown first, and
     * the next gate change or a return to the foreground tries again, so a
     * refusal can't loop or race its own stop (#1027 review 8). Then the
     * window hears it.
     */
    private fun onForegroundAnswer(ok: Boolean) {
        if (ok) {
            onServiceForeground(ok)
            return
        }
        running = false
        service.wanted = false
        shownMode = null
        answeringRefusal = true
        try {
            onServiceForeground(false)
        } finally {
            answeringRefusal = false
        }
    }

    private fun startService() {
        running = true
        service.wanted = true
        service.onForeground = ::onForegroundAnswer
        val start = mode()
        shownMode = start
        if (!service.start(start)) {
            // A refused start only means "not running" when no earlier
            // instance is still foreground; otherwise keep tracking it, so a
            // later gate change still stops it (and releases its wake lock).
            if (!service.inForeground) {
                running = false
                service.wanted = false
            }
        }
    }

    /**
     * Stop the keep-alive. A start still in flight (startForegroundService()
     * called, startForeground() not yet) must not be stopped from here —
     * Android 14+ kills the app for that (ForegroundServiceDidNotStartInTime).
     * The service then stops itself right after going foreground, because
     * [De1ConnectionService.wanted] is false.
     */
    private fun stopService() {
        running = false
        service.wanted = false
        if (!service.inForeground) return
        service.stop()
    }

    internal companion object {
        const val TAG = "BgConnController"

        /** Whether the device is currently on external power (AC / USB / wireless). */
        fun isPluggedIn(context: Context): Boolean {
            val status = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
            return (status?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0
        }
    }
}

/**
 * What the keep-alive service shows and how it holds its wake lock: the
 * firmware flash's text over the [window]'s over the keep-alive's.
 */
data class ServiceMode(
    val firmware: Boolean = false,
    val window: WindowView? = null,
    val wakeLock: WakeHold = WakeHold.None,
)

/** How the service holds its partial wake lock. */
sealed interface WakeHold {
    /** For as long as the service runs: a firmware flash only. */
    data object Untimed : WakeHold

    /** Released at monotonic [atMs] (`elapsedRealtime`). */
    data class Until(val atMs: Long) : WakeHold

    /** Not held. */
    data object None : WakeHold
}

/** What [BackgroundConnectionController] needs from the keep-alive service. */
interface KeepAliveService {
    /** The controller still wants the service (read by it on start). */
    var wanted: Boolean

    /** The running service has called startForeground(). */
    val inForeground: Boolean

    /** Called when a started service reaches the foreground (true) or its
     *  startForeground() is refused (false). */
    var onForeground: ((Boolean) -> Unit)?

    /** Ask for a foreground start; false when the platform refused it. */
    fun start(mode: ServiceMode): Boolean

    fun stop()

    /** Swap the running service's notification and wake lock in place. */
    fun update(mode: ServiceMode)
}

/** The real [De1ConnectionService]. */
private class AndroidKeepAliveService(private val context: Context) : KeepAliveService {
    override var wanted: Boolean
        get() = De1ConnectionService.wanted
        set(value) { De1ConnectionService.wanted = value }

    override val inForeground: Boolean get() = De1ConnectionService.inForeground

    override var onForeground: ((Boolean) -> Unit)?
        get() = De1ConnectionService.onForeground
        set(value) { De1ConnectionService.onForeground = value }

    override fun start(mode: ServiceMode): Boolean = runCatching {
        De1ConnectionService.mode = mode
        ContextCompat.startForegroundService(context, Intent(context, De1ConnectionService::class.java))
    }.onFailure { Log.w(BackgroundConnectionController.TAG, "could not start background-connection service", it) }
        .isSuccess

    override fun stop() {
        runCatching { context.stopService(Intent(context, De1ConnectionService::class.java)) }
    }

    override fun update(mode: ServiceMode) = De1ConnectionService.update(context, mode)
}
