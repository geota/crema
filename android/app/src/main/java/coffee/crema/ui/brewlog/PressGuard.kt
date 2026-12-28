package coffee.crema.ui.brewlog

import android.os.SystemClock
import android.view.KeyEvent
import android.view.ViewConfiguration
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView

/** From a recipe control to one that starts the DE1 in its place: as long as the core's `MODE_START_HOLD_MS`. */
internal const val START_AFTER_MS = 1_000L

/**
 * Which presses on Brew's recipe buttons count (recipe-brew-page.md section 4),
 * by web's rules (`press-guard.ts`).
 *
 * - A press, a finger's or a key's, belongs to what its button showed when it
 *   began: if that changed before the release, it does nothing. Another
 *   finger's press or release says nothing about it.
 * - A button that can start the DE1 and took the place of a recipe's button
 *   counts only a new press, begun [START_AFTER_MS] or more after it appeared
 *   and after every press from before it ended.
 * - Next, Pause and the other hand actions take a double tap as one, also one that began on Start.
 * - A button that ends the drink ignores a press begun within a double tap of
 *   the last action, or of the small buttons changing places.
 * - After a sheet, dialog or menu over them closes, none takes a press begun
 *   within [START_AFTER_MS]: it was meant for the sheet. The DE1's own mode
 *   buttons ask this alone ([takesUncovered]).
 * - Stop is never asked: it always goes.
 * - What a press asked for and still waits ([taps]) is off once the person
 *   does anything else: another press, a sheet over the page, or leaving it.
 *
 * It is the session's, not a button's, so drawing another button in the same
 * place doesn't reset it. Each button tells it what a press began on
 * ([pressOf]); the page around them tells it when the finger lifts
 * ([watchPresses]), so a press outlasts the button it began on.
 */
class PressGuard(private val clock: () -> Long = SystemClock::elapsedRealtime) {
    /** A button of a run under way (or its Stop), a recipe's Start at rest, or one that is no recipe's. */
    enum class Kind { Run, Rest, Other }

    /** What a button shows: [id] is its whole identity (action, recipe, run and step). */
    data class Control(
        val id: Any,
        /** It can start the DE1. */
        val starts: Boolean = false,
        /** It moves a recipe's hand steps: Next, Pause, Skip, Back. */
        val hand: Boolean = false,
        /** It ends the drink or drops its shot, for good. */
        val ends: Boolean = false,
    )

    /** [control] null: it began on another button. */
    private class Press(val place: String, val control: Control?, val at: Long, var lifting: Boolean = false)

    /** What stands somewhere. A start there takes presses begun from [startsFrom] on; null: any. */
    private class Place(val control: Any, val kind: Kind, val appearedAt: Long, var startsFrom: Long?)

    private val places = HashMap<String, Place>()

    /** Each press under way: a finger's by its pointer, the keyboard's by [KEY]. */
    private val presses = HashMap<Any, Press>()
    private var handActedAt: Long? = null

    /** When the small buttons last changed places, or a press last did something. */
    private var shiftedAt: Long? = null
    private var row: Any? = null

    /** Presses count from here on: a sheet that covered the buttons closed. */
    private var uncoveredFrom = Long.MIN_VALUE

    /** The last button whose click counted. */
    private var taken: Any? = null

    /** Changes with each thing the person does after a button's click, but for the same button again. */
    var taps = 0
        private set

    /** The person did something else: whatever still waits for an earlier press is off. */
    fun movedOn() {
        taps++
        taken = null
    }

    /** [by] went down somewhere on the page, on a button or not. */
    fun touched(by: Any) {
        val on = presses[by]?.control?.id
        if (on == null || on != taken) movedOn()
    }

    /** A sheet over the buttons closed. */
    fun uncovered() { uncoveredFrom = clock() + START_AFTER_MS }

    /** [place] shows [control] now. Picking another recipe swaps one Start at rest for another: no press was meant for the first. */
    fun shows(place: String, control: Any, kind: Kind = Kind.Run) {
        val was = places[place]
        if (was?.control == control) return
        val now = clock()
        val replaced = was?.kind == Kind.Run || was?.kind == Kind.Rest && kind == Kind.Run
        places[place] = Place(control, kind, now, if (replaced) now + START_AFTER_MS else null)
    }

    /** The small buttons are [actions] now, in order: any may stand where another did. */
    fun row(actions: Any) {
        if (row != null && row != actions) shiftedAt = clock()
        row = actions
    }

    /** [by] goes down on the button at [place], which shows [control]. */
    fun pressBegan(by: Any, place: String, control: Control) { presses[by] = Press(place, control, clock()) }

    /** [by] lifts: a click before its [pressEnded] is its own. */
    fun pressLifts(by: Any) { presses[by]?.lifting = true }

    /** [by] goes down with no other finger on the screen: any still held here lost its release. */
    fun fingerAlone(by: Any) = presses.keys.filter { it != KEY && it != by }.forEach(::pressEnded)

    fun pressEnded(by: Any) {
        val press = presses.remove(by) ?: return
        val now = clock()
        // It began on what stood there before: the new one waits from its end.
        places.values.forEach { if (it.startsFrom != null && press.at <= it.appearedAt) it.startsFrom = now + START_AFTER_MS }
    }

    /** A key goes down on the button at [place]; not a held key's repeats. */
    fun keyBegan(place: String, control: Control) {
        pressBegan(KEY, place, control)
        touched(KEY)
    }

    /** The key lifts over the button at [place], whose click comes now. The press, for [keyEnded]. */
    fun keyLifts(place: String): Any {
        val press = presses[KEY]
        if (press?.place == place) return press.also { it.lifting = true }
        pressEnded(KEY)
        return Press(place, null, clock(), lifting = true).also { presses[KEY] = it }
    }

    /** The key's press on the button at [place] was taken from it: canceled, or the focus left. */
    fun keyDropped(place: String) { if (presses[KEY]?.place == place) pressEnded(KEY) }

    fun keyEnded(press: Any) { if (presses[KEY] === press) pressEnded(KEY) }

    /** The press on the button at [place] whose click is handled now. */
    private fun lifting(place: String): Press? = presses.values.filter { it.lifting && it.place == place }.minByOrNull { it.at }

    /** Whether the click now handled on the start at [place] began with no sheet over it, nor just after one. */
    fun takesUncovered(place: String): Boolean = (lifting(place)?.at ?: clock()) >= uncoveredFrom

    /**
     * Whether the click now handled does what the button at [place] shows,
     * [control]. One with no press of its own is TalkBack's: a press of this
     * moment.
     */
    fun takes(place: String, control: Control): Boolean {
        val own = lifting(place)
        if (own != null && own.control?.id != control.id) return false
        val now = clock()
        val began = own?.at ?: now
        if (began < uncoveredFrom) return false
        fun doubles(at: Long?) = at != null && began - at < ViewConfiguration.getDoubleTapTimeout()
        val at = places[place]
        val from = at?.startsFrom
        // A finger down since before the start appeared holds it back until it lifts.
        if (control.starts && from != null && (began < from || presses.any { (by, it) -> by != KEY && it !== own && it.at <= at.appearedAt })) return false
        if (control.ends && doubles(shiftedAt)) return false
        if (control.hand && doubles(handActedAt)) return false
        // A double tap on Start doesn't take the first step's Next with it.
        if (control.hand || control.starts) handActedAt = now
        shiftedAt = now
        // TalkBack's click has no press to tell of.
        if (taken != control.id) movedOn()
        taken = control.id
        return true
    }

    private companion object {
        /** The keyboard's place among the fingers. */
        const val KEY = "key"
    }
}

/** Around all of Brew's buttons: tells [guard] when each finger lifts, and when its click is over. It takes nothing. */
internal fun Modifier.watchPresses(guard: PressGuard): Modifier = pointerInput(guard) {
    val down = HashSet<PointerId>()
    try {
        awaitPointerEventScope {
            while (true) {
                val changes = awaitPointerEvent(PointerEventPass.Initial).changes
                val began = changes.filter { it.pressed && !it.previousPressed }.map { it.id }
                changes.singleOrNull { it.pressed }?.takeIf { !it.previousPressed }?.let { guard.fingerAlone(it.id) }
                changes.forEach { if (it.pressed) down += it.id else guard.pressLifts(it.id) }
                // The click comes in the Main pass of the release: the press ends after it.
                val after = awaitPointerEvent(PointerEventPass.Final).changes
                began.forEach(guard::touched)
                after.forEach {
                    if (!it.pressed && down.remove(it.id)) guard.pressEnded(it.id)
                }
            }
        }
    } finally {
        down.forEach(guard::pressEnded)
    }
}

/** The keys a button takes as a click. */
private val CLICK_KEYS = setOf(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_SPACE)

/** The button at [place] shows [control]: tells [guard] what each press on it began on. Inside [watchPresses], ahead of the `clickable`. */
@Composable
internal fun Modifier.pressOf(guard: PressGuard, place: String, control: PressGuard.Control): Modifier {
    val shown by rememberUpdatedState(control)
    val view = LocalView.current
    return pointerInput(guard, place) {
        awaitPointerEventScope {
            while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach {
                if (it.pressed && !it.previousPressed) guard.pressBegan(it.id, place, shown)
            }
        }
    }.onFocusChanged { if (!it.hasFocus) guard.keyDropped(place) }.onPreviewKeyEvent { event ->
        val key = event.nativeKeyEvent
        if (key.keyCode !in CLICK_KEYS) return@onPreviewKeyEvent false
        // Taken back by the system, a window over the page say: `clickable` would click all the same.
        if (key.isCanceled) {
            guard.keyDropped(place)
            return@onPreviewKeyEvent true
        }
        when (key.action) {
            KeyEvent.ACTION_DOWN -> if (key.repeatCount == 0) guard.keyBegan(place, shown)
            // The click is part of this event: the press ends after it.
            KeyEvent.ACTION_UP -> guard.keyLifts(place).let { press -> view.post { guard.keyEnded(press) } }
        }
        false
    }
}

/** [place] shows [control] from this composition on. */
@Composable
internal fun PressGuard.Shows(place: String, control: Any, kind: PressGuard.Kind = PressGuard.Kind.Run) = SideEffect { shows(place, control, kind) }

/** While this is drawn, a sheet covers Brew's buttons: a tap meant for it that comes as it goes away is none of theirs. */
@Composable
internal fun PressGuard.Covered() = DisposableEffect(this) {
    movedOn()
    onDispose { uncovered() }
}

/** On Brew's page: leaving it, for another page or another app, is moving on. */
@Composable
internal fun PressGuard.OnPage() {
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    DisposableEffect(this, lifecycle) {
        val left = androidx.lifecycle.LifecycleEventObserver { _, event -> if (event == androidx.lifecycle.Lifecycle.Event.ON_PAUSE) movedOn() }
        lifecycle.addObserver(left)
        onDispose {
            lifecycle.removeObserver(left)
            movedOn()
        }
    }
}

/** The session's guard, for the sheets, dialogs and menus that may stand over Brew. */
internal val LocalPressGuard = staticCompositionLocalOf<PressGuard?> { null }

/** In an open sheet, dialog or menu: [Covered] on the session's guard. */
@Composable
internal fun CoversBrew() { LocalPressGuard.current?.Covered() }
