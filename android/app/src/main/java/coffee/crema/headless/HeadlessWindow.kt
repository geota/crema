package coffee.crema.headless

import coffee.crema.core.HeadlessOutcome
import coffee.crema.core.PowerEnd
import coffee.crema.core.PowerStatus

/** Why a headless window starts (session-holder deep dive §7.3). */
sealed interface WindowReason {
    /** Whether the window puts the DE1 to sleep rather than waking it. */
    val sleep: Boolean get() = false

    /**
     * The schedule's alarm (B1-4) with its [ticket]: the wake occurrence
     * (local wall-clock ms, the core's `schedule_next_due`), its UTC instant,
     * the schedule revision and the DE1 it was armed for. The window hands it
     * to the core ([WindowPort.scheduleWake]), where it is the schedule's own
     * power intent (SchedIdle, the occurrence's latch) if the ticket still
     * holds; the window never writes a wake for it (#821 design check, Q3).
     */
    data class ScheduledWake(val ticket: coffee.crema.core.ScheduleTicket) : WindowReason

    /**
     * The unattended wake's sleep backstop (B1-4 review 4): the cap ran out
     * with no session left to keep it (Crema's process died). A sleep like
     * the widget's, through the core's PowerIntent.
     */
    data object SleepBackstop : WindowReason {
        override val sleep: Boolean get() = true
    }

    /** The widget's Wake. */
    data object WidgetWake : WindowReason

    /** The widget's Sleep. */
    data object WidgetSleep : WindowReason {
        override val sleep: Boolean get() = true
    }

    /** An authenticated, current Shot done notification's sleep action. */
    data class NotificationAction(val receipt: coffee.crema.ShotSleepReceipt) : WindowReason {
        override val sleep: Boolean get() = true
    }
}

/** Whether the keep-alive service is up for a window's leg. */
enum class LegStart {
    /** The service was already in the foreground. */
    Running,

    /** Started; [HeadlessWindow.onServiceForeground] says how it went. */
    Pending,

    /** The platform refused the start. */
    Refused,
}

/** The prefs-dependent checks before a window may connect. */
sealed interface Preflight {
    data object Ok : Preflight

    /** Not known yet (prefs still loading): ask again. */
    data object Wait : Preflight

    /** The window can't run; [why] ends "Crema couldn't wake your DE1". */
    data class Fail(val why: String) : Preflight
}

/** The ongoing notification's content while a window runs. */
data class WindowView(
    val windowId: Int,
    val title: String,
    val text: String,
    /** Sleep now, Keep awake and Open: once awake. While waking the core
     *  takes neither action yet (the wake's report is still due). */
    val actions: Boolean,
    /** Turn off schedule (B1-swipe): a window the schedule's alarm started,
     *  in every phase, until Crema is opened (its Settings has the switch). */
    val turnOffSchedule: Boolean = false,
)

/** A window notice, posted only when Background wake updates is on (X37). */
sealed interface WindowNotice {
    data class CouldNotWake(val why: String) : WindowNotice

    data class CouldNotSleep(val why: String) : WindowNotice

    /** No READY link within the connect timeout of a window that started at [atWallMs]. */
    data class Unreachable(val atWallMs: Long, val sleep: Boolean) : WindowNotice

    /** A Sleep someone asked for went out, and the DE1 never reported it: it may be asleep. */
    data object SleepUnconfirmed : WindowNotice

    /** A sleep found the DE1 doing something. */
    data object Busy : WindowNotice

    /** The ceiling passed with the DE1 still awake. */
    data object StillAwake : WindowNotice
}

/** A Wake or [sleep] on its way, asked at wall-clock [atWallMs]. */
data class Asking(val sleep: Boolean, val atWallMs: Long)

/** One ask's answer: what it did, and the core power intent it became (null
 *  when none stands for it: answered at once, or refused). */
data class Ask(val outcome: HeadlessOutcome, val intent: UInt?)

/** What the window needs from the session and the platform. */
interface WindowPort {
    /** Monotonic ms (`elapsedRealtime`): every deadline. */
    fun now(): Long

    /** Wall-clock ms: labels only. */
    fun wallNow(): Long

    /** "06:30" for wall-clock [wallMs]. */
    fun timeLabel(wallMs: Long): String

    /** The checks a window can make before it connects. */
    fun preflight(): Preflight

    /** The DE1 link is READY now. */
    fun de1Ready(): Boolean

    /** Turn the controller's headless leg on, consuming the start's
     *  exemption synchronously. */
    fun startLeg(): LegStart

    /** Turn the headless leg off. */
    fun stopLeg()

    /** Ask the core for a wake (`headless_wake`): its one power intent until
     *  monotonic [untilMs] (null: the core's minute), which the core sends
     *  itself once its fence admits it. */
    fun wake(unattended: Boolean, untilMs: Long?): Ask

    /** Hand the schedule's alarm, its [ticket], to the core
     *  (`schedule_alarm`): the
     *  schedule's own power intent, once per occurrence, standing for its
     *  grace. [HeadlessOutcome.GONE] with no intent: not due (fired
     *  already, by the tick or an earlier alarm, or no longer the
     *  schedule's). */
    fun scheduleWake(ticket: coffee.crema.core.ScheduleTicket): Ask

    /** Ask the core for a guarded sleep (`ask_headless_sleep`) until
     *  [untilMs], writing nothing: it goes out only through [admitSleep]. */
    fun sleep(untilMs: Long?): Ask

    /** A notification's [receipt] still matches the live authority, on a
     *  READY link to its machine: checked at each admission, never at the
     *  ask, so a Sleep now tapped while disconnected waits for the link
     *  (#1027b review 1). */
    fun authorized(receipt: coffee.crema.ShotSleepReceipt): Boolean

    /** Admit guarded sleep [intent] now (`admit_headless_sleep`) under
     *  [token]: never a new ask. Its prepared command is accepted again at
     *  transport entry, with [receipt] rechecked there. */
    fun admitSleep(intent: UInt, token: String, receipt: coffee.crema.ShotSleepReceipt?): HeadlessOutcome

    /** What became of [intent] (`power_status`). */
    fun status(intent: UInt): PowerStatus

    /** Withdraw [intent] (`cancel_power`): nothing of it goes out after. */
    fun cancel(intent: UInt)

    /** When the core's idle timer will sleep the DE1, on [now]'s clock. */
    fun sleepDueMs(): Long?

    /** "Keep awake": use, for the core's idle timer (X36). */
    fun keepAwake()

    /** Show [view] in the ongoing notification (null: the window is over),
     *  holding the wake lock until [wakeLockUntil] when only the window
     *  keeps the service. */
    fun show(view: WindowView?, wakeLockUntil: Long?)

    /** The backstop alarm for window [windowId] at monotonic [atMs]. */
    fun armBackstop(windowId: Int, atMs: Long)

    fun cancelBackstop()

    fun notice(notice: WindowNotice)

    /** `endSession(HeadlessDone)`. */
    fun endSession()

    fun log(line: String)
}

/**
 * The headless window (session-holder deep dive §7.3, #821): Crema woke with
 * no screen to wake or sleep the DE1, and nobody is watching.
 *
 * Starting (the service confirms the foreground) → Connecting (waiting for
 * the core to send the ask) → Waking (the wake went out) → Awake (until the
 * DE1 reports Sleep) → ended; a sleep window goes Connecting → Sleeping
 * instead. Every deadline is an absolute [WindowPort.now], checked on every
 * input and by [check]; nothing waits out a whole period.
 *
 * - **The core holds the ask** (#1027 review): each Wake or Sleep (the
 *   window's own, a widget tap, a notification action, Keep awake) goes to
 *   the core at once, link or no link, as its one power intent, superseding
 *   whatever stood there (a scheduled wake, the opposite tap). The core
 *   sends it when its fence admits it, within the window's deadline, and
 *   says what became of it ([WindowPort.status]); the window only renders
 *   that. It holds and retries nothing itself: a sleep it asked is guarded,
 *   so the window admits it on each input (a notification's only while its
 *   receipt is authorized, checked there and not at the ask), but never
 *   asks anew, so a sleep the core dropped (Crema opened, the link it was
 *   asked on gone, something newer) stays dropped. Each ask has its own
 *   intent, and the window's end withdraws only its own.
 * - **One wake.** The core writes one wake per link; [wakeSent] marks that
 *   it went out. An awake DE1 gets no wake and no sleep duty: the window
 *   ends. A link drop while waking waits for the reconnect (up to
 *   [CONNECT_TIMEOUT_MS] from the wake) and its report (a full
 *   [WAKING_TIMEOUT_MS] after that reconnect): the wake may have taken, and
 *   the core keeps its unattended cap across the drop, so the window must
 *   stay to see the core sleep it.
 * - **The core sleeps it** (X36): its idle timer, with the 2 h cap for an
 *   unattended wake on Never. The window ends on the Sleep report; at the
 *   core's due time plus [CEILING_SLACK_MS] it posts "still awake" and ends.
 * - **Ending** is one latched step: the ask withdrawn, the backstop
 *   cancelled, then the session ends if the window built it and nobody
 *   opened Crema since, else only the headless leg drops.
 * - **Opening Crema** detaches the window: it keeps its leg until the DE1
 *   sleeps or the ceiling passes, then drops it, never ending the session.
 * - **An outer bound**: [WINDOW_MAX_MS] from the start ends any window,
 *   whatever its phase (posting "still awake" for an awake DE1, never
 *   writing Sleep), so a countdown pinned for hours can't hold the service
 *   and its wake lock for good. No ask stands past it, and it is checked
 *   before anything is admitted.
 *
 * Main thread only.
 */
class HeadlessWindow(private val port: WindowPort) {

    enum class Phase { Starting, Connecting, Waking, Sleeping, Awake }

    /** The running window's phase; null with no window. */
    var phase: Phase? = null
        private set

    /** The running window's id; notification actions and the backstop carry it. */
    var windowId: Int = 0
        private set

    /** The last ask: what the window is for. */
    private var reason: WindowReason = WindowReason.WidgetWake
    private var builtSession = false

    /** Crema was opened during the window. */
    var detached = false
        private set

    /** A wake of this window went out. */
    var wakeSent = false
        private set

    /** A wake of this window went out, and the DE1 hasn't reported awake since. */
    private var wakeOut = false

    /** The DE1 was awake on this window: a sleep that doesn't happen leaves
     *  the window Awake. */
    private var wasAwake = false

    /** The schedule's alarm started this window (Turn off schedule). */
    private var scheduled = false

    /** A scheduled wake's ask went to the core (it waits for the preflight). */
    private var scheduleAsked = false

    /** The window's ask standing in the core; null with none (answered or
     *  ended). */
    private var intent: UInt? = null

    /** What [WindowPort.status] last said of [intent]. */
    private var intentSent = false

    /** The guarded sleep's token. */
    private var token = ""
    private var tokens = 0

    private var preflightOk = false
    private var linkReady = false

    /** The DE1's last reported state on this window: asleep or not, null before one. */
    private var machineAsleep: Boolean? = null

    /** The current phase's deadline. */
    private var deadline = 0L

    /** Waking: when the wake went out (or the schedule's was seen). */
    private var wakingSince = 0L

    /** Awake: the core's sleep time plus the slack, the last one known. */
    private var ceiling = 0L

    /** Awake: the core's sleep time the window last saw. */
    private var lastDue: Long? = null

    /** Awake: the ceiling once a sleep time passed and the core counted down
     *  again (its Sleep didn't land): later sleep times don't move it (#1015). */
    private var firedCeiling: Long? = null

    private var startedWallMs = 0L

    /** When the newest ask went to the core: monotonic, for its connect
     *  time, and wall-clock, for [asking]. */
    private var askedAt = 0L
    private var askedWallMs = 0L

    /** [WINDOW_MAX_MS] after the start, monotonic: the window ends then. */
    private var windowEnd = 0L

    /** What [update] last showed and armed. */
    private var shownView: WindowView? = null
    private var shownUntil = Long.MIN_VALUE / 2
    /** A backstop alarm is armed and hasn't fired: one that fired is used
     *  up, so the next [update] arms one again however little the deadline
     *  moved (#1029 1027-12). */
    private var backstopArmed = false
    private var readyInMin: Int? = null

    /** A window is running. */
    val live: Boolean get() = phase != null

    /** The Wake or Sleep the DE1 hasn't answered yet, for the widget (#824);
     *  null with none, or with the DE1 awake and no Sleep asked. */
    val asking: Asking?
        get() = when {
            !live -> null
            phase == Phase.Awake && (intent == null || !reason.sleep) -> null
            else -> Asking(reason.sleep, askedWallMs)
        }

    val notificationReceipt: coffee.crema.ShotSleepReceipt?
        get() = (reason as? WindowReason.NotificationAction)?.receipt?.takeIf { live }

    /** A window the schedule's alarm started is running: its Turn off
     *  schedule action applies. */
    val scheduledWindow: Boolean get() = live && scheduled

    /** A window is running and nobody has opened Crema during it: a swipe
     *  from recents is ignored (X38). */
    val unattended: Boolean get() = live && !detached

    /**
     * Start a window for [reason]. [builtSession]: this start built the
     * session, so the window may end it. [appInFront]: Crema is open, so
     * there is no window, only the core's ask. A start while a window runs is
     * an ask to it (see [ask]).
     */
    fun start(reason: WindowReason, builtSession: Boolean, appInFront: Boolean) {
        if (live) {
            ask(reason)
            return
        }
        if (appInFront) {
            when {
                // In process, the same latch as the tick (deep dive §7.4).
                reason is WindowReason.ScheduledWake ->
                    port.log("Scheduled wake, Crema open: ${port.scheduleWake(reason.ticket).outcome}")
                reason.sleep -> {
                    // Asked and admitted once, by its authority now: Crema
                    // open, the link is normally ready. Nobody admits it
                    // later, so one not out now is withdrawn.
                    val receipt = (reason as? WindowReason.NotificationAction)?.receipt
                    val asked = port.sleep(null)
                    val id = asked.intent
                    val outcome = if (id != null && (receipt == null || port.authorized(receipt))) {
                        port.admitSleep(id, receipt?.token ?: "open-${++tokens}", receipt)
                    } else {
                        asked.outcome
                    }
                    if (id != null && outcome != HeadlessOutcome.SENT && outcome != HeadlessOutcome.ALREADY_THERE) port.cancel(id)
                    port.log("Headless sleep, Crema open: $outcome")
                }
                else -> port.log("Headless wake, Crema open: ${port.wake(unattended = false, untilMs = null).outcome}")
            }
            return
        }
        this.reason = reason
        this.builtSession = builtSession
        scheduled = reason is WindowReason.ScheduledWake
        scheduleAsked = false
        windowId = nextWindowId++
        detached = false
        wakeSent = false
        wakeOut = false
        wasAwake = false
        intent = null
        intentSent = false
        preflightOk = false
        // As it is: a link that is up already says nothing new until it drops.
        linkReady = port.de1Ready()
        machineAsleep = null
        readyInMin = null
        shownView = null
        shownUntil = Long.MIN_VALUE / 2
        backstopArmed = false
        startedWallMs = port.wallNow()
        phase = Phase.Starting
        windowEnd = port.now() + WINDOW_MAX_MS
        deadline = port.now() + FOREGROUND_TIMEOUT_MS
        port.log("Headless window $windowId started: $reason")
        when (val pre = port.preflight()) {
            is Preflight.Fail -> {
                fail(pre.why)
                return
            }
            Preflight.Ok -> preflightOk = true
            Preflight.Wait -> Unit
        }
        val leg = port.startLeg()
        if (leg == LegStart.Refused) {
            fail("Android didn't let Crema start in the background.")
            return
        }
        // The ask goes to the core now, whatever the link (#1027 review 4):
        // nothing older can go out after it.
        if (!forward(reason)) return
        if (leg == LegStart.Running) {
            port.log("Headless window $windowId: service already in the foreground")
            connect()
        } else {
            update()
        }
    }

    /** The service reached the foreground ([ok]) or couldn't. */
    fun onServiceForeground(ok: Boolean) {
        if (phase != Phase.Starting) return
        if (ok) {
            port.log("Headless window $windowId: service in the foreground")
            connect()
        } else {
            fail("Android didn't let Crema start in the background.")
        }
    }

    /** The DE1 link is READY, or not. */
    fun onLink(ready: Boolean) {
        val changed = ready != linkReady
        linkReady = ready
        if (!ready && changed && !reason.sleep && (phase == Phase.Connecting || phase == Phase.Sleeping)) {
            // The link dropped with a Wake asked and not sent, a Sleep's
            // report still due perhaps (#1029 1027-5): the core keeps the
            // Wake for the next link, so the window waits a wake's connect
            // time for it, from the ask, and says so if none comes.
            phase = Phase.Connecting
            deadline = maxOf(deadline, askedAt + CONNECT_TIMEOUT_MS)
        }
        if (phase == Phase.Waking && changed) {
            // A drop right after the wake: the DE1 may be awake from it, so
            // give the reconnect a first connect's time from the wake, then a
            // full minute for its report. Only a reconnect inside that wait
            // gets the minute, so a flapping link ends by the wait plus one
            // minute.
            val now = port.now()
            deadline = if (ready) {
                if (now < wakingSince + CONNECT_TIMEOUT_MS) {
                    now + WAKING_TIMEOUT_MS
                } else {
                    minOf(deadline, now + WAKING_TIMEOUT_MS)
                }
            } else {
                maxOf(deadline, wakingSince + CONNECT_TIMEOUT_MS)
            }
        }
        drive()
    }

    /** The paired DE1 was forgotten, or another took its place: the core
     *  dropped what was asked of it, and this window has nothing to wait for. */
    fun onDe1Gone() {
        if (!live) return
        port.log("Headless window $windowId: its DE1 is no longer the paired one")
        val ask = asking
        if (ask != null && !detached) {
            val text = "Crema connected to another DE1."
            port.notice(if (ask.sleep) WindowNotice.CouldNotSleep(text) else WindowNotice.CouldNotWake(text))
        }
        end()
    }

    /** A machine state report: asleep (Sleep or GoingToSleep) or not. */
    fun onMachineState(asleep: Boolean) {
        machineAsleep = asleep
        if (!asleep) wakeOut = false
        when (phase) {
            // A Sleep asked while the wake was in flight goes out from Awake
            // (drive): this report answered the wake.
            Phase.Waking -> if (!asleep) awake()
            Phase.Sleeping -> if (asleep) {
                if (reason.sleep) {
                    port.log("Headless window $windowId: the DE1 is asleep")
                    end()
                    return
                }
                // A Wake asked while the sleep was in flight: the core sends
                // it now that the DE1 reported (drive sees it go out).
                phase = Phase.Connecting
                deadline = port.now() + WAKING_TIMEOUT_MS
            }
            Phase.Awake -> if (asleep) {
                if (!askStands()) {
                    port.log("Headless window $windowId: the DE1 is asleep")
                    end()
                    return
                }
                // Keep awake, asked as the core's Sleep was landing: this is
                // that Sleep's report, not the end. The core wakes the DE1
                // again (drive sees it go out).
                port.log("Headless window $windowId: the DE1 fell asleep, $reason still stands")
                phase = Phase.Connecting
                deadline = port.now() + WAKING_TIMEOUT_MS
            }
            else -> Unit
        }
        drive()
    }

    /** The DE1 hasn't answered the window's newest ask yet, as the core has
     *  it now: a report that doesn't end it is older (#1029 1027b-10). */
    private fun askStands(): Boolean = intent?.let {
        when (port.status(it)) {
            PowerStatus.Waiting, PowerStatus.Sent -> true
            else -> false
        }
    } == true

    /** The core's time to ready, whole minutes, null when not heating. */
    fun onTimeToReady(minutes: Int?) {
        readyInMin = minutes
        drive()
    }

    /** Crema came to the front. */
    fun onAppForeground() {
        if (!live || detached) return
        detached = true
        port.log("Headless window $windowId: Crema opened, the window detaches")
        // A wake not out yet is attended now: asked again as such (the same
        // intent), so it doesn't get the unattended cap (X36).
        if (phase != Phase.Starting && !sync()) return
        if (intent != null && !reason.sleep && !intentSent && !forward(reason)) return
        drive()
    }

    /** "Sleep now" from window [id]'s notification. */
    fun sleepNow(id: Int, receipt: coffee.crema.ShotSleepReceipt? = null) {
        if (!live || id != windowId) return
        ask(receipt?.let { WindowReason.NotificationAction(it) } ?: WindowReason.WidgetSleep)
    }

    /** "Keep awake" from window [id]'s notification: a newer ask, the user's
     *  Wake, superseding a Sleep now still waiting (#1027 review 2), and use
     *  for the core's idle timer. */
    fun keepAwake(id: Int) {
        if (!live || id != windowId || phase != Phase.Awake) return
        if (!forward(WindowReason.WidgetWake, user = true)) return
        port.keepAwake()
        // The user's own Keep awake: the core's next sleep time counts.
        lastDue = null
        firedCeiling = null
        drive()
    }

    /**
     * A Wake or Sleep asked while the window runs (a widget tap, a
     * notification action, Sleep now): the window is now for it, and the core
     * holds it as its newest intent (see the class docs). A second scheduled
     * alarm is not an ask.
     */
    private fun ask(next: WindowReason) {
        if (phase == null) return
        if (next is WindowReason.ScheduledWake) {
            port.log("Headless window $windowId: already running ($reason)")
            return
        }
        if (!forward(next)) return
        drive()
    }

    /**
     * Hand [next] to the core as its newest power intent, standing until the
     * window's deadline for it (never past the outer bound), and render the
     * answer. [user]: the user's own Wake (Keep awake), never unattended.
     * Returns false once it ended the window.
     */
    private fun forward(next: WindowReason, user: Boolean = false): Boolean {
        reason = next
        val now = port.now()
        askedAt = now
        askedWallMs = port.wallNow()
        if (next is WindowReason.ScheduledWake) return forwardSchedule(next)
        val timeout = if (next.sleep) SLEEP_CONNECT_TIMEOUT_MS else CONNECT_TIMEOUT_MS
        // A fresh wait for the new ask, before anything is written.
        if (phase == Phase.Connecting) deadline = now + timeout
        val until = minOf(windowEnd, now + FOREGROUND_TIMEOUT_MS + timeout)
        val answer = if (next.sleep) {
            val receipt = (next as? WindowReason.NotificationAction)?.receipt
            token = receipt?.token ?: "window-$windowId-${++tokens}"
            port.sleep(until)
        } else {
            port.wake(unattended = !detached && !user, untilMs = until)
        }
        intent = answer.intent
        intentSent = false
        port.log("Headless window $windowId: asked $next (${answer.outcome})")
        return render(answer.outcome)
    }

    /**
     * The schedule's alarm to the core, once the preflight passes: the core
     * checks the occurrence against the schedule the prefs load hands it.
     * Not due there (fired already, or edited since the alarm was armed):
     * nothing for the window to do, so it ends quietly. Returns false once
     * it ended the window.
     */
    private fun forwardSchedule(next: WindowReason.ScheduledWake): Boolean {
        if (!preflightOk) return true
        scheduleAsked = true
        val answer = port.scheduleWake(next.ticket)
        intent = answer.intent
        intentSent = false
        port.log("Headless window $windowId: asked $next (${answer.outcome})")
        if (answer.intent == null && answer.outcome == HeadlessOutcome.GONE) {
            port.log("Headless window $windowId: the scheduled wake isn't due")
            end()
            return false
        }
        return render(answer.outcome)
    }

    /** The core's answer to an ask or an admission. Returns false once it
     *  ended the window. */
    private fun render(outcome: HeadlessOutcome): Boolean = when (outcome) {
        HeadlessOutcome.SENT -> {
            sent()
            true
        }
        HeadlessOutcome.ALREADY_THERE -> {
            intent = null
            answered(sent = false)
        }
        // Waiting in the core, which sends it (a wake) or takes it on the
        // next admission (a sleep).
        HeadlessOutcome.NOT_READY -> true
        HeadlessOutcome.GONE -> sync()
        HeadlessOutcome.BUSY -> if (reason.sleep) {
            port.notice(WindowNotice.Busy)
            notDone("the DE1 is busy")
        } else {
            fail(refusal(outcome))
            false
        }
        else -> if ((wasAwake || wakeSent) && reason.sleep) {
            notDone("Sleep refused ($outcome)")
        } else {
            fail(refusal(outcome))
            false
        }
    }

    /** What became of the window's ask, from the core. Returns false once it
     *  ended the window. */
    private fun sync(): Boolean {
        val id = intent ?: return true
        return when (val status = port.status(id)) {
            PowerStatus.Waiting -> {
                intentSent = false
                true
            }
            PowerStatus.Sent -> {
                sent()
                true
            }
            is PowerStatus.Ended -> {
                intent = null
                when (val end = status.end) {
                    is PowerEnd.Answered -> answered(end.sent)
                    else -> dropped(end)
                }
            }
            PowerStatus.Unknown -> {
                intent = null
                dropped(null)
            }
        }
    }

    /** The ask's command went out (the window moves on once the service is
     *  in the foreground). */
    private fun sent() {
        intentSent = true
        if (!reason.sleep) {
            wakeSent = true
            wakeOut = true
        }
        when (phase) {
            Phase.Starting, null -> Unit
            Phase.Connecting, Phase.Awake, Phase.Waking, Phase.Sleeping -> if (reason.sleep) {
                if (phase != Phase.Sleeping) {
                    port.log("Headless window $windowId: sleep written")
                    phase = Phase.Sleeping
                    deadline = port.now() + SLEEP_CONFIRM_MS
                }
            } else if (phase == Phase.Connecting || phase == Phase.Sleeping) {
                port.log("Headless window $windowId: wake written")
                phase = Phase.Waking
                wakingSince = port.now()
                deadline = wakingSince + WAKING_TIMEOUT_MS
            }
        }
    }

    /** The DE1 shows the ask ([sent]: by its command). Returns false once it
     *  ended the window. */
    private fun answered(sent: Boolean): Boolean {
        if (reason.sleep) {
            port.log("Headless window $windowId: the DE1 is asleep")
            end()
            return false
        }
        if (sent) wakeSent = true
        if (wakeSent || wasAwake) {
            if (phase != Phase.Awake && phase != Phase.Starting) awake()
            return true
        }
        // Someone else woke it: their session's rules sleep it, not ours.
        port.log("Headless window $windowId: the DE1 is already awake, nothing to do")
        end()
        return false
    }

    /** The core dropped the ask ([why]; null: not known). Returns false once
     *  it ended the window. */
    private fun dropped(why: PowerEnd?): Boolean {
        // Its deadline is the window's own: the deadlines end it.
        if (why == PowerEnd.Expired) return true
        port.log("Headless window $windowId: the core dropped $reason (${why ?: "unknown"})")
        if (wasAwake || wakeSent) return notDone("dropped")
        // A sleep that went out may have landed: no failure to report.
        if (why == PowerEnd.LinkLost && !detached && !intentSent) {
            val text = "The DE1 disconnected."
            port.notice(if (reason.sleep) WindowNotice.CouldNotSleep(text) else WindowNotice.CouldNotWake(text))
        }
        end()
        return false
    }

    /** An ask that won't happen ([why]): with the window's wake out, it
     *  carries on as the wake window, Awake if the DE1 is, else waiting for
     *  the wake's answer, to see the core sleep it; else it ends, as it does
     *  with the DE1 asleep again and no wake on its way: that Sleep report
     *  is past, so nothing else would end it. Returns false once it ended
     *  the window. */
    private fun notDone(why: String): Boolean {
        intent?.let { port.cancel(it) }
        intent = null
        if ((!wasAwake && !wakeSent) || (wasAwake && machineAsleep == true && !wakeOut)) {
            port.log("Headless window $windowId: $why")
            end()
            return false
        }
        port.log("Headless window $windowId: $why, the wake window carries on")
        reason = WindowReason.WidgetWake
        if (wasAwake && machineAsleep != true) {
            phase = Phase.Awake
        } else if (phase != Phase.Waking && phase != Phase.Starting) {
            phase = Phase.Waking
            deadline = maxOf(deadline, port.now() + WAKING_TIMEOUT_MS)
        }
        return true
    }

    /**
     * The window that built the session ended, and its end is still on its
     * way to the session owner while this newer window runs on the same
     * session (a queued action started it): this window owns the session
     * now, so its own end ends it (#1029 1027-11).
     */
    fun adoptSession() {
        if (live) builtSession = true
    }

    /** The backstop alarm for window [id] fired. */
    fun onBackstop(id: Int) {
        if (!live || id != windowId) return
        backstopArmed = false
        drive()
    }

    /** Check the deadlines (a periodic tick). */
    fun check() = drive()

    /** The next deadline that ends something, for the backstop and the wake lock. */
    private fun nextDeadline(): Long = minOf(windowEnd, if (phase == Phase.Awake) ceiling else deadline)

    private fun connect() {
        val timeout = if (reason.sleep) SLEEP_CONNECT_TIMEOUT_MS else CONNECT_TIMEOUT_MS
        enter(Phase.Connecting, timeout)
    }

    private fun enter(next: Phase, timeout: Long) {
        phase = next
        deadline = port.now() + timeout
        if (next == Phase.Waking) wakingSince = port.now()
        drive()
    }

    private fun awake() {
        phase = Phase.Awake
        wasAwake = true
        ceiling = port.now() + UNATTENDED_FALLBACK_MS
        lastDue = null
        firedCeiling = null
        port.log("Headless window $windowId: the DE1 is awake")
    }

    /** Act on what is known now, then check the deadlines. */
    private fun drive() {
        val current = phase ?: return
        // The outer bound first: nothing is admitted past it (#1027 review 9).
        if (port.now() >= windowEnd) {
            checkDeadlines()
            return
        }
        if ((!preflightOk || (notificationReceipt != null && current == Phase.Connecting)) && current != Phase.Starting) {
            when (val pre = port.preflight()) {
                is Preflight.Fail -> {
                    fail(pre.why)
                    return
                }
                Preflight.Ok -> preflightOk = true
                Preflight.Wait -> Unit
            }
        }
        // A scheduled wake waits for the preflight to hand its alarm over.
        val schedule = reason as? WindowReason.ScheduledWake
        if (schedule != null && !scheduleAsked && preflightOk && current != Phase.Starting) {
            if (!forwardSchedule(schedule)) return
        }
        if (current != Phase.Starting) {
            if (!sync()) return
            // The window's guarded sleep goes out only through its
            // admission, a notification's only while its receipt holds.
            val id = intent
            val receipt = notificationReceipt
            if (id != null && reason.sleep && !intentSent && preflightOk && (receipt == null || port.authorized(receipt))) {
                if (!render(port.admitSleep(id, token, receipt))) return
            }
        }
        if (!checkDeadlines()) return
        update()
    }

    /** Returns false once a deadline ended the window. */
    private fun checkDeadlines(): Boolean {
        val now = port.now()
        if (phase != null && now >= windowEnd) {
            port.log("Headless window $windowId: the outer bound passed")
            if (!detached && machineAsleep == false) port.notice(WindowNotice.StillAwake)
            end()
            return false
        }
        when (phase) {
            Phase.Starting -> if (now >= deadline) {
                fail("Android didn't let Crema start in the background.")
                return false
            }
            Phase.Connecting -> if (now >= deadline) {
                if (reason is WindowReason.ScheduledWake && linkReady) {
                    port.log("Headless window $windowId: the schedule didn't wake the DE1")
                } else if (!detached) {
                    port.notice(WindowNotice.Unreachable(startedWallMs, reason.sleep))
                }
                end()
                return false
            }
            Phase.Waking -> if (now >= deadline) {
                // With a Sleep asked since, a wake that never landed is what was asked.
                if (!detached && !reason.sleep) port.notice(WindowNotice.CouldNotWake("The DE1 didn't wake."))
                end()
                return false
            }
            Phase.Sleeping -> if (now >= deadline) {
                port.log("Headless window $windowId: the DE1 never reported Sleep")
                if (!detached) {
                    when (reason) {
                        // The backstop's own Sleep: nobody waits for word of it.
                        WindowReason.SleepBackstop -> Unit
                        WindowReason.WidgetSleep, is WindowReason.NotificationAction -> port.notice(WindowNotice.SleepUnconfirmed)
                        // A Wake asked since still waits for that report.
                        WindowReason.WidgetWake, is WindowReason.ScheduledWake ->
                            port.notice(WindowNotice.CouldNotWake("The DE1 didn't wake."))
                    }
                }
                end()
                return false
            }
            Phase.Awake -> {
                port.sleepDueMs()?.let { due ->
                    // The core's sleep time passed and it counted down again:
                    // its Sleep went out and the DE1 stayed awake. The window
                    // keeps that ceiling, so an unconfirmed Sleep can't rearm
                    // the window, the wake lock and the backstop again and
                    // again (#1015). Use before the time passes still moves it.
                    val previous = lastDue
                    if (firedCeiling == null && previous != null && now >= previous && due > previous) {
                        firedCeiling = previous + CEILING_SLACK_MS
                        port.log("Headless window $windowId: the core's Sleep didn't land")
                    }
                    lastDue = due
                    ceiling = firedCeiling ?: (due + CEILING_SLACK_MS)
                }
                if (now >= ceiling) {
                    if (!detached) port.notice(WindowNotice.StillAwake)
                    end()
                    return false
                }
            }
            null -> return false
        }
        return true
    }

    /** The notification, the wake lock and the backstop, from the state now:
     *  only when the text changed or the deadline moved by more than
     *  [REARM_SLACK_MS] (a pinned idle timer moves it on every tick). */
    private fun update() {
        val current = phase ?: return
        val until = nextDeadline()
        val view = view(current)
        val moved = kotlin.math.abs(until - shownUntil) > REARM_SLACK_MS || !backstopArmed
        if (view == shownView && !moved) return
        shownView = view
        if (moved) shownUntil = until
        // The lock outlasts the deadline by the slack, so a deadline that
        // moved on by less than it is still covered.
        port.show(view, shownUntil + REARM_SLACK_MS)
        if (moved) {
            port.armBackstop(windowId, shownUntil)
            backstopArmed = true
        }
    }

    private fun view(current: Phase): WindowView {
        val (title, text) = when (current) {
            Phase.Starting, Phase.Connecting ->
                if (reason.sleep) "Putting your DE1 to sleep" to "Connecting…" else "Waking your DE1" to "Connecting…"
            Phase.Waking -> "Waking your DE1" to "Waiting for the DE1…"
            Phase.Sleeping -> "Putting your DE1 to sleep" to "Waiting for the DE1…"
            Phase.Awake -> {
                val due = port.sleepDueMs()?.let { port.timeLabel(port.wallNow() + (it - port.now())) }
                val ready = readyInMin
                when {
                    ready != null && ready > 0 -> "Ready in $ready min" to (due?.let { "Sleeps at $it" } ?: "Heating")
                    due != null -> "Ready · sleeps at $due" to "Crema keeps your DE1 connected."
                    else -> "Ready" to "Crema keeps your DE1 connected."
                }
            }
        }
        return WindowView(windowId, title, text, actions = current == Phase.Awake, turnOffSchedule = scheduled && !detached)
    }

    private fun refusal(outcome: HeadlessOutcome): String = when (outcome) {
        HeadlessOutcome.FIRMWARE_UPDATE -> "A firmware update holds the DE1."
        HeadlessOutcome.READ_ONLY -> "This device is a remote: its hub drives the DE1."
        HeadlessOutcome.BUSY -> "The DE1 is busy."
        else -> "The DE1 refused ($outcome)."
    }

    private fun fail(why: String) {
        port.log("Headless window $windowId: $why")
        if (reason.sleep) port.notice(WindowNotice.CouldNotSleep(why)) else port.notice(WindowNotice.CouldNotWake(why))
        end()
    }

    /** The one end: the ask withdrawn, backstop off, then the session (if
     *  ours and unopened) or just the leg. */
    private fun end() {
        if (phase == null) return
        intent?.let { port.cancel(it) }
        intent = null
        val ownSession = builtSession && !detached
        phase = null
        port.log("Headless window $windowId ended")
        port.cancelBackstop()
        // The session's end closes the service; the leg's drop clears the
        // window's text and timed wake lock.
        if (ownSession) port.endSession() else port.stopLeg()
    }

    companion object {
        /** The service has this long to reach the foreground. */
        const val FOREGROUND_TIMEOUT_MS = 10_000L

        /** A wake window gives up on the link after this long. */
        const val CONNECT_TIMEOUT_MS = 10 * 60_000L

        /** A sleep window gives up sooner: a widget tap wants an answer. */
        const val SLEEP_CONNECT_TIMEOUT_MS = 2 * 60_000L

        /** A sent wake the DE1 hasn't answered in this long failed. */
        const val WAKING_TIMEOUT_MS = 60_000L

        /** A sent Sleep the DE1 hasn't confirmed in this long. */
        const val SLEEP_CONFIRM_MS = 60_000L

        /** The ceiling past the core's sleep time (#821 design check). */
        const val CEILING_SLACK_MS = 15 * 60_000L

        /** The ceiling before the core gives a sleep time: the unattended
         *  cap plus the slack. */
        const val UNATTENDED_FALLBACK_MS = 120 * 60_000L + CEILING_SLACK_MS

        /** How far a deadline may move before the backstop and the wake
         *  lock are re-armed. */
        const val REARM_SLACK_MS = 60_000L

        /** The outer bound from a window's start (#968): past any connect,
         *  wake and 2 h cap with slack, so only a countdown pinned for hours
         *  (use at the group head, an error state) reaches it. */
        const val WINDOW_MAX_MS = 4 * 60 * 60_000L

        /** Process-wide, so a stale action from an earlier window never matches. */
        private var nextWindowId = 1
    }
}
