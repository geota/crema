package coffee.crema.headless

import android.app.Application
import android.os.SystemClock
import coffee.crema.WakeNotices
import coffee.crema.ble.BackgroundConnectionController
import coffee.crema.core.CremaBridge
import coffee.crema.core.HeadlessOutcome
import coffee.crema.core.PowerStatus
import java.util.Date

/** The [HeadlessWindow]'s session and platform side, in the session that runs it. */
internal class AndroidWindowPort(
    private val app: Application,
    private val bridge: CremaBridge,
    /** Apply a core output (the lane), optionally bound to a notification. */
    private val deliver: (String, (() -> Boolean)?) -> Unit,
    private val notificationAuthorized: (coffee.crema.ShotSleepReceipt) -> Boolean,
    private val leg: BackgroundConnectionController,
    /** The DE1 state byte the link reported last, which can be ahead of the core's. */
    private val latestState: () -> UByte?,
    /** "Keep awake" as use, for the core's idle timer. */
    private val keepAwake: () -> Unit,
    private val preflight: () -> Preflight,
    private val de1Ready: () -> Boolean,
    /** `endSession(HeadlessDone)`. */
    private val endSession: () -> Unit,
    private val appendLog: (String) -> Unit,
) : WindowPort {
    override fun now() = SystemClock.elapsedRealtime()

    override fun wallNow() = System.currentTimeMillis()

    override fun timeLabel(wallMs: Long): String = android.text.format.DateFormat.getTimeFormat(app).format(Date(wallMs))

    override fun preflight() = preflight.invoke()

    override fun de1Ready() = de1Ready.invoke()

    override fun startLeg() = leg.startHeadlessLeg()

    override fun stopLeg() = leg.stopHeadlessLeg()

    override fun wake(unattended: Boolean, untilMs: Long?): Ask = ask("Headless wake") {
        bridge.headlessWake(now().toULong(), unattended, untilMs?.toULong()).also { deliver(it.output, null) }
    }

    /** The core checks the ticket against the schedule revision as
     *  committed now (an alarm on its way when the schedule changed is
     *  stale), and the DE1 it was armed for on the link. */
    override fun scheduleWake(ticket: coffee.crema.core.ScheduleTicket): Ask = ask("Scheduled wake") {
        val utc = wallNow()
        bridge.setScheduleRevision(WakeAlarms.revision(app))
        bridge.scheduleAlarm(ticket, coffee.crema.ui.ScheduleClock.localNowMs(utc), utc, now().toULong())
            .also { deliver(it.output, null) }
    }

    override fun sleep(untilMs: Long?): Ask = ask("Headless sleep") {
        bridge.askHeadlessSleep(now().toULong(), untilMs?.toULong()).also { deliver(it.output, null) }
    }

    override fun authorized(receipt: coffee.crema.ShotSleepReceipt) = notificationAuthorized(receipt)

    override fun admitSleep(intent: UInt, token: String, receipt: coffee.crema.ShotSleepReceipt?): HeadlessOutcome = ask("Headless sleep") {
        bridge.admitHeadlessSleep(intent, token, now().toULong()).also { deliverGuarded(it.output, token, receipt) }
    }.outcome

    /** A prepared Sleep goes out only if the core accepts it again at the
     *  BLE transport entry (and a notification's receipt still holds): a
     *  newer ask or state report can invalidate it while queued. `behind` is
     *  only about water, which a window never starts. */
    private fun deliverGuarded(output: String, token: String, receipt: coffee.crema.ShotSleepReceipt?) {
        deliver(output) {
            (receipt == null || notificationAuthorized(receipt)) && bridge.acceptRequest(token, now().toULong(), latestState(), behind = false)
        }
    }

    /** A status the bridge couldn't give: still waiting (the window's
     *  deadlines end it). */
    override fun status(intent: UInt): PowerStatus = runCatching { bridge.powerStatus(intent) }.getOrDefault(PowerStatus.Waiting)

    override fun cancel(intent: UInt) {
        runCatching { bridge.cancelPower(intent) }.onFailure { appendLog("Cancel power intent failed: ${it.javaClass.simpleName}") }
    }

    override fun sleepDueMs(): Long? = runCatching { bridge.idleSleepDueMs()?.toLong() }.getOrNull()

    override fun keepAwake() = keepAwake.invoke()

    override fun show(view: WindowView?, wakeLockUntil: Long?) = leg.showWindow(view, wakeLockUntil)

    override fun armBackstop(windowId: Int, atMs: Long) = WindowActionReceiver.armBackstop(app, windowId, atMs)

    override fun cancelBackstop() = WindowActionReceiver.cancelBackstop(app)

    /** A notification, and the widget's own word for it (#824), which needs
     *  no permission. */
    override fun notice(notice: WindowNotice) {
        coffee.crema.widget.WidgetStore.failed(app, notice)
        WakeNotices.post(app, notice, ::timeLabel)
    }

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

    /** A bridge call that failed is "not ready" with no intent: the window
     *  ends on its deadline. */
    private fun ask(label: String, block: () -> coffee.crema.core.HeadlessResult): Ask = runCatching {
        block().let { Ask(it.outcome, it.intent) }
    }.getOrElse {
        appendLog("$label failed: ${it.javaClass.simpleName}")
        Ask(HeadlessOutcome.NOT_READY, null)
    }
}
