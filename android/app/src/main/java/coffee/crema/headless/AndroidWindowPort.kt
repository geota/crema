package coffee.crema.headless

import android.app.Application
import android.os.SystemClock
import coffee.crema.WakeNotices
import coffee.crema.ble.BackgroundConnectionController
import coffee.crema.core.CremaBridge
import coffee.crema.core.HeadlessOutcome
import java.util.Date

/** The [HeadlessWindow]'s session and platform side, in the session that runs it. */
internal class AndroidWindowPort(
    private val app: Application,
    private val bridge: CremaBridge,
    /** Apply a core output (the lane), optionally bound to a notification. */
    private val deliver: (String, (() -> Boolean)?) -> Unit,
    private val notificationAuthorized: (coffee.crema.ShotSleepReceipt) -> Boolean,
    private val leg: BackgroundConnectionController,
    /** "Keep awake" as use, for the core's idle timer. */
    private val keepAwake: () -> Unit,
    private val preflight: () -> Preflight,
    /** `endSession(HeadlessDone)`. */
    private val endSession: () -> Unit,
    private val appendLog: (String) -> Unit,
) : WindowPort {
    override fun now() = SystemClock.elapsedRealtime()

    override fun wallNow() = System.currentTimeMillis()

    override fun timeLabel(wallMs: Long): String = android.text.format.DateFormat.getTimeFormat(app).format(Date(wallMs))

    override fun preflight() = preflight.invoke()

    override fun startLeg() = leg.startHeadlessLeg()

    override fun stopLeg() = leg.stopHeadlessLeg()

    override fun wake(unattended: Boolean): HeadlessOutcome = call("Headless wake") {
        bridge.headlessWake(now().toULong(), unattended).also { deliver(it.output, null) }.outcome
    }

    override fun sleep(receipt: coffee.crema.ShotSleepReceipt?): HeadlessOutcome = call("Headless sleep") {
        if (receipt == null) {
            bridge.headlessSleep(now().toULong()).also { deliver(it.output, null) }.outcome
        } else if (!notificationAuthorized(receipt)) {
            appendLog("Sleep now: the notice is no longer authorized")
            HeadlessOutcome.READ_ONLY
        } else {
            val prepared = bridge.prepareHeadlessSleep(receipt.token, now().toULong())
            // Same command, accepted only at the existing BLE transport entry.
            // A newer request or state report can invalidate it while queued.
            deliver(prepared.output) {
                notificationAuthorized(receipt) && bridge.acceptHeadlessSleep(receipt.token, now().toULong())
            }
            prepared.outcome
        }
    }

    override fun sleepDueMs(): Long? = runCatching { bridge.idleSleepDueMs()?.toLong() }.getOrNull()

    override fun keepAwake() = keepAwake.invoke()

    override fun show(view: WindowView?, wakeLockUntil: Long?) = leg.showWindow(view, wakeLockUntil)

    override fun armBackstop(binding: WindowActionBinding, atMs: Long) = WindowActionReceiver.armBackstop(app, binding, atMs)

    override fun cancelActions(binding: WindowActionBinding) = WindowActionReceiver.cancelActions(app, binding)

    override fun notice(notice: WindowNotice) = WakeNotices.post(app, notice, ::timeLabel)

    override fun endSession() = endSession.invoke()

    /** The in-app log, and logcat: the window's milestones carry the
     *  timestamps the headless start-up measurement reads (#821). */
    override fun log(line: String) {
        android.util.Log.i(TAG, line)
        appendLog(line)
    }

    private companion object {
        const val TAG = "HeadlessWindow"
    }

    /** A bridge call that failed is "not ready": the window asks again on its
     *  next input, until its deadline. */
    private fun call(label: String, block: () -> HeadlessOutcome): HeadlessOutcome = runCatching(block).getOrElse {
        appendLog("$label failed: ${it.javaClass.simpleName}")
        HeadlessOutcome.NOT_READY
    }
}
