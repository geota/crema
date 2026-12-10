package coffee.crema.headless

import coffee.crema.core.HeadlessOutcome

/** Why a headless window starts (session-holder deep dive §7.3). */
sealed interface WindowReason {
    /** Whether the window puts the DE1 to sleep rather than waking it. */
    val sleep: Boolean get() = false

    /**
     * The schedule's alarm. The core schedule wakes the DE1 (the occurrence's
     * latch, SchedIdle); the window never writes a wake for it (#821 design
     * check, Q3). [occurrenceLocalMs] is the occurrence it fired for, local
     * wall-clock ms, for the core once PR 4 hands it over.
     */
    data class ScheduledWake(val occurrenceLocalMs: Long) : WindowReason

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
)

/** A window notice, posted only when Background wake updates is on (X37). */
sealed interface WindowNotice {
    data class CouldNotWake(val why: String) : WindowNotice

    data class CouldNotSleep(val why: String) : WindowNotice

    /** No READY link within the connect timeout of a window that started at [atWallMs]. */
    data class Unreachable(val atWallMs: Long, val sleep: Boolean) : WindowNotice

    /** A sleep found the DE1 doing something. */
    data object Busy : WindowNotice

    /** The ceiling passed with the DE1 still awake. */
    data object StillAwake : WindowNotice
}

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

    /** Turn the controller's headless leg on, consuming the start's
     *  exemption synchronously. */
    fun startLeg(): LegStart

    /** Turn the headless leg off. */
    fun stopLeg()

    /** The core's one-way wake (`headless_wake`). */
    fun wake(unattended: Boolean): HeadlessOutcome

    /** The core's one-way sleep (`headless_sleep`); bound notification
     * actions must still match the live authority before that call. */
    fun sleep(receipt: coffee.crema.ShotSleepReceipt? = null): HeadlessOutcome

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
 * Starting (the service confirms the foreground) → Connecting (a READY link
 * to the remembered DE1) → Waking (the core's one-way wake went out) → Awake
 * (until the DE1 reports Sleep) → ended; a sleep window goes Connecting →
 * Sleeping instead. Every deadline is an absolute [WindowPort.now], checked on
 * every input and by [check]; nothing waits out a whole period.
 *
 * - **One wake.** [wakeSent] latches for the window: no second wake after a
 *   refusal, a failed write or a link drop. An awake DE1 gets no wake and no
 *   sleep duty: the window ends. A link drop while waking waits for the
 *   reconnect (up to [CONNECT_TIMEOUT_MS] from the wake) and its report (a
 *   full [WAKING_TIMEOUT_MS] after that reconnect): the
 *   wake may have taken, and the core keeps its unattended cap across the
 *   drop, so the window must stay to see the core sleep it.
 * - **The core sleeps it** (X36): its idle timer, with the 2 h cap for an
 *   unattended wake on Never. The window ends on the Sleep report; at the
 *   core's due time plus [CEILING_SLACK_MS] it posts "still awake" and ends.
 * - **Ending** is one latched step: the backstop is cancelled, then the
 *   session ends if the window built it and nobody opened Crema since,
 *   else only the headless leg drops.
 * - **Opening Crema** detaches the window: it keeps its leg until the DE1
 *   sleeps or the ceiling passes, then drops it, never ending the session.
 * - **The last ask wins** (#968): a Wake or Sleep (widget, notification)
 *   while a window runs replaces what the window is for. Nothing written
 *   yet (Starting, Connecting): the window turns around. A wake in flight
 *   (Waking): the Sleep is held and goes out once the DE1 reports awake; a
 *   sleep in flight (Sleeping): the Wake is held and goes out once it
 *   reports Sleep. The core takes no second write until that report, and a
 *   wake that never lands leaves nothing to undo.
 * - **An outer bound**: [WINDOW_MAX_MS] from the start ends any window,
 *   whatever its phase (posting "still awake" for an awake DE1, never
 *   writing Sleep), so a countdown pinned for hours can't hold the service
 *   and its wake lock for good.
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

    private var reason: WindowReason = WindowReason.WidgetWake
    private var builtSession = false

    /** Crema was opened during the window. */
    var detached = false
        private set

    /** The window's one wake went out (or the schedule's, for a scheduled wake). */
    var wakeSent = false
        private set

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

    private var startedWallMs = 0L

    /** [WINDOW_MAX_MS] after the start, monotonic: the window ends then. */
    private var windowEnd = 0L

    /** A Sleep asked while the wake is in flight, or a Wake asked while the
     *  sleep is: what goes out on the DE1's report (last ask wins). */
    private var held: WindowReason? = null

    /** What [update] last showed and armed. */
    private var shownView: WindowView? = null
    private var shownUntil = Long.MIN_VALUE / 2
    private var readyInMin: Int? = null

    /** A window is running. */
    val live: Boolean get() = phase != null

    val notificationReceipt: coffee.crema.ShotSleepReceipt?
        get() = (reason as? WindowReason.NotificationAction)?.receipt?.takeIf { live }

    /** A window is running and nobody has opened Crema during it: a swipe
     *  from recents is ignored (X38). */
    val unattended: Boolean get() = live && !detached

    /**
     * Start a window for [reason]. [builtSession]: this start built the
     * session, so the window may end it. [appInFront]: Crema is open, so
     * there is no window, only the gated one-way call. A start while a
     * window runs is an ask to it: the last ask wins (see [ask]).
     */
    fun start(reason: WindowReason, builtSession: Boolean, appInFront: Boolean) {
        if (live) {
            ask(reason)
            return
        }
        if (appInFront) {
            when {
                reason is WindowReason.ScheduledWake -> Unit // the core schedule wakes in process
                reason.sleep -> port.log("Headless sleep, Crema open: ${port.sleep((reason as? WindowReason.NotificationAction)?.receipt)}")
                else -> port.log("Headless wake, Crema open: ${port.wake(unattended = false)}")
            }
            return
        }
        this.reason = reason
        this.builtSession = builtSession
        windowId = nextWindowId++
        detached = false
        wakeSent = false
        preflightOk = false
        linkReady = false
        machineAsleep = null
        held = null
        readyInMin = null
        shownView = null
        shownUntil = Long.MIN_VALUE / 2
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
        when (port.startLeg()) {
            LegStart.Running -> {
                port.log("Headless window $windowId: service already in the foreground")
                connect()
            }
            LegStart.Pending -> update()
            LegStart.Refused -> fail("Android didn't let Crema start in the background.")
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

    /** A machine state report: asleep (Sleep or GoingToSleep) or not. */
    fun onMachineState(asleep: Boolean) {
        machineAsleep = asleep
        when (phase) {
            // A Sleep held while the wake was in flight goes out from Awake
            // (drive): this report cleared the core's write latch.
            Phase.Waking -> if (!asleep) awake()
            Phase.Sleeping -> if (asleep) {
                val wake = held
                if (wake != null) {
                    // The Wake asked while the sleep was in flight: one wake,
                    // now that the DE1 is asleep.
                    port.log("Headless window $windowId: the DE1 is asleep, the held Wake goes out")
                    turnTo(wake)
                    return
                }
                port.log("Headless window $windowId: the DE1 is asleep")
                end()
                return
            }
            Phase.Awake -> if (asleep) {
                port.log("Headless window $windowId: the DE1 is asleep")
                end()
                return
            }
            else -> Unit
        }
        drive()
    }

    /** The core schedule woke the DE1. */
    fun onScheduleWoke() {
        if (reason !is WindowReason.ScheduledWake || wakeSent) return
        if (phase != Phase.Connecting) return
        wakeSent = true
        enter(Phase.Waking, WAKING_TIMEOUT_MS)
    }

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
        drive()
    }

    /** "Sleep now" from window [id]'s notification. */
    fun sleepNow(id: Int, receipt: coffee.crema.ShotSleepReceipt? = null) {
        if (!live || id != windowId) return
        ask(receipt?.let { WindowReason.NotificationAction(it) } ?: WindowReason.WidgetSleep)
    }

    /**
     * A Wake or Sleep asked while the window runs: the last ask wins (#968).
     * The same direction as the window's is absorbed (and drops a held
     * opposite ask); the other one turns the window around before anything
     * is written, is held while a write is in flight, and in Awake is
     * "Sleep now".
     */
    private fun ask(next: WindowReason) {
        val current = phase ?: return
        if (next is WindowReason.ScheduledWake) {
            // The schedule's alarm, not a user's ask: the core schedule wakes.
            port.log("Headless window $windowId: already running ($reason)")
            return
        }
        val inFlightSleep = current == Phase.Sleeping
        val windowSleeps = inFlightSleep || (current != Phase.Waking && current != Phase.Awake && reason.sleep)
        if (next.sleep == windowSleeps) {
            if (held != null) port.log("Headless window $windowId: ${held} dropped, $next asked again")
            else port.log("Headless window $windowId: already running ($reason)")
            held = null
            return
        }
        when (current) {
            Phase.Starting, Phase.Connecting -> {
                port.log("Headless window $windowId: turned around to $next")
                turnTo(next)
            }
            Phase.Waking, Phase.Sleeping -> {
                port.log("Headless window $windowId: $next held until the DE1 reports")
                held = next
                drive()
            }
            Phase.Awake -> {
                // Sleep now: the write is drive's, as for a held Sleep.
                held = next
                drive()
            }
        }
    }

    /** Before anything is written (or once a held ask is due): the window is
     *  now for [next], from a fresh connect. */
    private fun turnTo(next: WindowReason) {
        reason = next
        held = null
        wakeSent = false
        if (phase == Phase.Starting) drive() else connect()
    }

    /** The core's one-way sleep from Awake (Sleep now, or a held Sleep). Not
     *  ready yet (a profile upload's guard): held, and asked again on the
     *  next input or tick. Returns false once it ended the window. */
    private fun writeSleep(asked: WindowReason): Boolean {
        when (val outcome = port.sleep((asked as? WindowReason.NotificationAction)?.receipt)) {
            HeadlessOutcome.SENT -> {
                port.log("Headless window $windowId: sleep written")
                phase = Phase.Sleeping
                deadline = port.now() + SLEEP_CONFIRM_MS
            }
            HeadlessOutcome.ALREADY_THERE -> {
                end()
                return false
            }
            HeadlessOutcome.BUSY -> port.notice(WindowNotice.Busy)
            HeadlessOutcome.NOT_READY -> held = asked
            else -> port.log("Headless window $windowId: Sleep now refused ($outcome)")
        }
        return true
    }

    /** "Keep awake" from window [id]'s notification. */
    fun keepAwake(id: Int) {
        if (!live || id != windowId || phase != Phase.Awake) return
        port.keepAwake()
        drive()
    }

    /** The backstop alarm for window [id] fired. */
    fun onBackstop(id: Int) {
        if (!live || id != windowId) return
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
        ceiling = port.now() + UNATTENDED_FALLBACK_MS
        port.log("Headless window $windowId: the DE1 is awake")
    }

    /** Act on what is known now, then check the deadlines. */
    private fun drive() {
        val current = phase ?: return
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
        // Waking too: a reconnect mid-wake comes back here, and only the
        // latch keeps it from waking twice.
        if ((current == Phase.Connecting || current == Phase.Waking) && preflightOk && linkReady) {
            if (!act()) return
        }
        // A Sleep held while the wake was in flight, or not ready a moment ago.
        val sleep = held
        if (current == Phase.Awake && sleep != null && sleep.sleep) {
            held = null
            if (!writeSleep(sleep)) return
        }
        if (!checkDeadlines()) return
        update()
    }

    /** The one machine write of a connected window, guarded by [wakeSent].
     *  Returns false once it ended. */
    private fun act(): Boolean {
        val scheduled = reason is WindowReason.ScheduledWake
        when {
            reason.sleep -> when (val outcome = port.sleep(notificationReceipt)) {
                HeadlessOutcome.SENT -> {
                    port.log("Headless window $windowId: sleep written")
                    phase = Phase.Sleeping
                    deadline = port.now() + SLEEP_CONFIRM_MS
                }
                HeadlessOutcome.NOT_READY -> Unit
                HeadlessOutcome.ALREADY_THERE -> {
                    port.log("Headless window $windowId: the DE1 is already asleep")
                    end()
                    return false
                }
                HeadlessOutcome.BUSY -> {
                    port.notice(WindowNotice.Busy)
                    end()
                    return false
                }
                else -> {
                    failSleep(refusal(outcome))
                    return false
                }
            }
            scheduled -> {
                // The core schedule wakes it. Once the DE1 has reported a state
                // the wake is due now; without one shortly, it was missed or the
                // DE1 was already awake.
                if (machineAsleep != null && !wakeSent) {
                    deadline = minOf(deadline, port.now() + WAKING_TIMEOUT_MS)
                }
            }
            wakeSent -> Unit // the latch: never a second wake
            else -> when (val outcome = port.wake(unattended = !detached)) {
                HeadlessOutcome.SENT -> {
                    port.log("Headless window $windowId: wake written")
                    wakeSent = true
                    phase = Phase.Waking
                    wakingSince = port.now()
                    deadline = wakingSince + WAKING_TIMEOUT_MS
                }
                HeadlessOutcome.NOT_READY -> Unit
                HeadlessOutcome.ALREADY_THERE -> {
                    // Someone else woke it: their session's rules sleep it, not ours.
                    port.log("Headless window $windowId: the DE1 is already awake, nothing to do")
                    end()
                    return false
                }
                else -> {
                    fail(refusal(outcome))
                    return false
                }
            }
        }
        return true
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
                // With a Sleep held, a wake that never landed is what was asked.
                if (!detached && held == null) port.notice(WindowNotice.CouldNotWake("The DE1 didn't wake."))
                end()
                return false
            }
            Phase.Sleeping -> if (now >= deadline) {
                port.log("Headless window $windowId: the DE1 never reported Sleep")
                end()
                return false
            }
            Phase.Awake -> {
                port.sleepDueMs()?.let { ceiling = it + CEILING_SLACK_MS }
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
        val moved = kotlin.math.abs(until - shownUntil) > REARM_SLACK_MS
        if (view == shownView && !moved) return
        shownView = view
        if (moved) shownUntil = until
        // The lock outlasts the deadline by the slack, so a deadline that
        // moved on by less than it is still covered.
        port.show(view, shownUntil + REARM_SLACK_MS)
        if (moved) port.armBackstop(windowId, shownUntil)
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
        return WindowView(windowId, title, text, actions = current == Phase.Awake)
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

    private fun failSleep(why: String) {
        port.log("Headless window $windowId: $why")
        port.notice(WindowNotice.CouldNotSleep(why))
        end()
    }

    /** The one end: backstop off, then the session (if ours and unopened)
     *  or just the leg. */
    private fun end() {
        if (phase == null) return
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
