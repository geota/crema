package coffee.crema.ble

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import coffee.crema.R
import coffee.crema.SessionOwner
import coffee.crema.headless.WindowActionReceiver

/**
 * A `connectedDevice` foreground service that keeps Crema's process — and thus
 * the DE1 BLE link and its auto-reconnect loop — alive while the screen is off
 * (geota/crema#65).
 *
 * Without it, Android freezes a backgrounded process (Doze / app-standby), so a
 * DE1 that dropped or power-cycled while the screen was off would go unnoticed
 * and never reconnect until the user reopened the app. This service is purely a
 * keep-alive: it holds a partial wake lock and an ongoing notification; the
 * actual BLE work stays in [De1BleManager] / [NordicBleTransport] on the app's
 * own coroutine scopes, which keep running now that the process isn't frozen.
 *
 * [BackgroundConnectionController] owns when it runs — only while a DE1
 * connection is live/pursued, the user has opted in, AND the device is on
 * external power (so a battery device is never drained). It is not sticky and
 * stops itself if the app is swiped away, so "quit means quit" — except during
 * an unattended headless window, which a swipe doesn't end (X38).
 *
 * A headless window (#821) shows its own text and actions here, below a
 * firmware flash's; the notification is always silent and low priority (X37).
 * The wake lock is held as [ServiceMode.wakeLock] says: untimed only for a
 * firmware flash, otherwise timed or not held (B1-wakelock).
 */
class De1ConnectionService : Service() {

    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Background connection",
            NotificationManager.IMPORTANCE_LOW, // silent — no sound / vibration
        ).apply {
            description = "Keeps your DE1 connected while the screen is off."
            setShowBadge(false)
        }
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val mode = mode
        // Always go foreground first: a service started with
        // startForegroundService() that stops before calling startForeground()
        // crashes the app on Android 14+ (ForegroundServiceDidNotStartInTime).
        // A revoked Nearby devices permission (or a background start the
        // platform no longer allows) refuses it: stop, and say so (row 18).
        try {
            goForeground(this, NOTIF_ID, buildNotification(this, mode))
        } catch (e: Exception) {
            // SecurityException, or ForegroundServiceStartNotAllowedException.
            Log.w(TAG, "startForeground refused", e)
            inForeground = false
            // Stopped before the answer: nothing it sets off can start a new
            // instance that this stop would then end (#1027 review 8).
            stopSelf(startId)
            onForeground?.invoke(false)
            return START_NOT_STICKY
        }
        inForeground = true
        onForeground?.invoke(true)
        // The controller may have changed its mind while this start was in
        // flight (e.g. the DE1 link paused right after the setting turned on):
        // it leaves the stop to us, now that the promise is kept.
        if (!wanted) {
            stopSelf()
            return START_NOT_STICKY
        }
        instance = this
        holdWakeLock(mode.wakeLock)
        // NOT sticky: if the OS reclaims us, the controller re-decides on the next
        // app launch rather than restarting a bare keep-alive on its own.
        return START_NOT_STICKY
    }

    /** The user swiped Crema out of recents → quit means quit: end the session
     *  and stop keeping the process alive (START_NOT_STICKY prevents any
     *  restart). Ending the session is a no-op on a normal swipe, whose
     *  activity finish already ended it; it matters after a destroy without
     *  finishing ("Don't keep activities", reclaim), when no activity is left
     *  to finish and this service keeps the process alive past the swipe.
     *  The owner decides: an unattended headless window carries on (X38), and
     *  so does this service. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        if ((application as? SessionOwner)?.taskRemoved() != false) stopSelf()
    }

    override fun onDestroy() {
        inForeground = false
        if (instance === this) instance = null
        releaseWakeLock()
        super.onDestroy()
    }

    /**
     * Hold the wake lock as [hold] says. Untimed only for a firmware flash,
     * which must not stall mid-write and ends on its own; the lock still
     * lives no longer than this service (released in onDestroy). A headless
     * window's is timed to its deadline and the charging keep-alive's to
     * [KeepAliveLock]'s, or not held, so a wall tablet stays under Android
     * vitals' 2 h line (session-holder deep dive §7.7, B1-wakelock). A lapsed
     * lock never stops the service: only the CPU may sleep.
     */
    @android.annotation.SuppressLint("WakelockTimeout")
    private fun holdWakeLock(hold: WakeHold) {
        val at = android.os.SystemClock.elapsedRealtime()
        val timeoutMs = (hold as? WakeHold.Until)?.atMs?.let { end ->
            if (end <= at) 0L else end - at
        }
        // A notification change can replay a timed mode after its deadline.
        // Never reacquire then, or extend a short remaining hold by rounding
        // its timeout up again; the controller already rounded its deadline.
        if (hold == WakeHold.None || timeoutMs == 0L) {
            runCatching { wakeLock?.takeIf { it.isHeld }?.release() }
                .onFailure { Log.w(TAG, "wake lock release failed", it) }
            Log.i(TAG, "background-connection service running — no wake lock")
            return
        }
        // A denied WAKE_LOCK (OEM AppOps quirk) must degrade to "no wake lock",
        // not crash the app (geota/crema#72) — the foreground service alone
        // still keeps the process unfrozen.
        val lock = wakeLock ?: runCatching {
            getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, WAKE_TAG)
                .apply { setReferenceCounted(false) }
        }
            .onFailure { Log.w(TAG, "wake lock unavailable — continuing without it", it) }
            .getOrNull()
            ?.also { wakeLock = it }
        if (lock == null) {
            Log.i(TAG, "background-connection service running — wake lock unavailable")
            return
        }
        // Not reference counted: a re-acquire replaces the timeout, and an
        // untimed acquire cancels one.
        runCatching {
            if (timeoutMs == null) lock.acquire() else lock.acquire(timeoutMs)
        }.onFailure { Log.w(TAG, "wake lock acquire failed", it) }
        Log.i(TAG, "background-connection service running — wake lock ${if (timeoutMs != null) "held for ${timeoutMs / 1000} s" else "held"}")
    }

    private fun releaseWakeLock() {
        runCatching { wakeLock?.takeIf { it.isHeld }?.release() }
            .onFailure { Log.w(TAG, "wake lock release failed", it) }
        wakeLock = null
        Log.i(TAG, "background-connection service stopped")
    }

    companion object {
        /**
         * Whether [BackgroundConnectionController] still wants the service.
         * Main thread only (the controller and these callbacks both run there).
         */
        @Volatile
        internal var wanted = false

        /** The running service has called startForeground() — only then may
         *  the controller stop it directly. */
        @Volatile
        internal var inForeground = false

        /** What the service shows and how it holds the wake lock: set before
         *  a start (read in onStartCommand) and by [update]. Main thread. */
        @Volatile
        internal var mode = ServiceMode()

        /** The controller's answer for a start: foreground reached, or refused. */
        @Volatile
        internal var onForeground: ((Boolean) -> Unit)? = null

        /** startForeground(), a seam: a test makes it throw as a revoked
         *  permission does. */
        @androidx.annotation.VisibleForTesting
        internal var goForeground: (Service, Int, Notification) -> Unit = { service, id, notification ->
            service.startForeground(id, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        }

        /** The running instance, for [update]'s wake lock. Main thread. */
        private var instance: De1ConnectionService? = null

        /**
         * Swap the RUNNING service's notification (firmware flash, window,
         * keep-alive) and wake lock in place — same id, so it replaces the
         * foreground notification, never a restart. A no-op on the service
         * when it isn't foreground (its start reads [mode]).
         */
        // Without POST_NOTIFICATIONS Android 13+ silently drops this post,
        // exactly as it hides the notification startForeground() shows. The
        // service keeps running either way.
        @android.annotation.SuppressLint("NotificationPermission")
        fun update(context: Context, next: ServiceMode) {
            mode = next
            if (!inForeground) return
            runCatching {
                context.getSystemService(NotificationManager::class.java)
                    .notify(NOTIF_ID, buildNotification(context, next))
            }.onFailure { Log.w(TAG, "notification update failed", it) }
            instance?.holdWakeLock(next.wakeLock)
        }

        internal fun buildNotification(context: Context, mode: ServiceMode): Notification {
            val window = mode.window.takeIf { !mode.firmware }
            val (title, text) = when {
                mode.firmware -> "Updating DE1 firmware" to "Keep the DE1 nearby. If it stops, the DE1 keeps its current firmware."
                window != null -> window.title to window.text
                else -> "Crema is keeping your DE1 connected" to "Reconnects the machine even while the screen is off."
            }
            val open = context.packageManager.getLaunchIntentForPackage(context.packageName)?.let { launch ->
                android.app.PendingIntent.getActivity(context, 0, launch, android.app.PendingIntent.FLAG_IMMUTABLE)
            }
            return NotificationCompat.Builder(context, CHANNEL_ID)
                .setSmallIcon(R.drawable.ic_stat_bluetooth)
                .setContentTitle(title)
                .setContentText(text)
                .setContentIntent(open)
                .apply {
                    if (window != null && window.actions) {
                        addAction(0, "Sleep now", WindowActionReceiver.pending(context, WindowActionReceiver.ACTION_SLEEP_NOW, window.windowId))
                        addAction(0, "Keep awake", WindowActionReceiver.pending(context, WindowActionReceiver.ACTION_KEEP_AWAKE, window.windowId))
                        // Three actions at most: a tap on the notice opens Crema too.
                        if (open != null && !window.turnOffSchedule) addAction(0, "Open", open)
                    }
                    if (window != null && window.turnOffSchedule) {
                        addAction(0, "Turn off schedule", WindowActionReceiver.pending(context, WindowActionReceiver.ACTION_TURN_OFF_SCHEDULE, window.windowId))
                    }
                }
                .setOngoing(true)
                .setShowWhen(false)
                .setSilent(true)
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setCategory(NotificationCompat.CATEGORY_SERVICE)
                .build()
        }

        private const val TAG = "De1ConnectionService"
        private const val CHANNEL_ID = "de1_background_connection"
        private const val NOTIF_ID = 4265
        private const val WAKE_TAG = "crema:de1-connection"
    }
}
