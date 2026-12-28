package coffee.crema.ui.brewlog

import android.os.SystemClock
import android.view.ViewConfiguration
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput

/** From a recipe control to one that starts the DE1 in its place: as long as the core's `MODE_START_HOLD_MS`. */
internal const val START_AFTER_MS = 1_000L

/**
 * Which presses on Brew's recipe buttons count (recipe-brew-page.md section 4).
 * A second tap meant for Next must never land on the Start that took its
 * place, and one step's Next never on the next step's.
 *
 * - A button that can start the DE1 and took the place of a recipe's button
 *   counts only a new press, begun [START_AFTER_MS] or more after it appeared
 *   and after the press on the old one ended.
 * - Any other button ignores a press begun within a double tap of the last.
 * - Stop is never asked: it always goes.
 *
 * It is the session's, not a button's, so drawing another button in the same
 * place doesn't reset it. [watchPresses] tells it when each press begins and
 * ends; a click with none (a keyboard, TalkBack) is a press of that moment.
 */
class PressGuard(private val clock: () -> Long = SystemClock::elapsedRealtime) {
    /** A button of a run under way (or its Stop), a recipe's Start at rest, or one that is no recipe's. */
    enum class Kind { Run, Rest, Other }

    private class Place(val control: Any, val kind: Kind, var since: Long, val replaced: Boolean)

    private val places = HashMap<String, Place>()
    private var downAt: Long? = null
    private var lastUpAt: Long? = null

    /** [place] shows [control] now. Picking another recipe swaps one Start at rest for another: no press was meant for the first. */
    fun shows(place: String, control: Any, kind: Kind = Kind.Run) {
        val was = places[place]
        if (was?.control == control) return
        places[place] = Place(control, kind, clock(), replaced = was?.kind == Kind.Run || was?.kind == Kind.Rest && kind == Kind.Run)
    }

    fun pressBegan() { downAt = clock() }

    fun pressEnded() {
        val began = downAt ?: return
        val now = clock()
        downAt = null
        lastUpAt = now
        // It began on what stood there before: the new one waits from its end.
        places.values.forEach { if (began < it.since) it.since = now }
    }

    /** Whether the click now handled counts; [starts]: it can start the DE1. */
    fun takes(place: String, starts: Boolean): Boolean {
        val began = downAt ?: clock()
        if (lastUpAt?.let { began - it < ViewConfiguration.getDoubleTapTimeout() } == true) return false
        val at = places[place] ?: return true
        if (starts && at.replaced && began - at.since < START_AFTER_MS) return false
        // With no press of its own to end, this is it.
        if (downAt == null) lastUpAt = began
        return true
    }
}

/** Tells [guard] when each press inside begins and ends, ahead of the buttons; takes nothing. */
internal fun Modifier.watchPresses(guard: PressGuard): Modifier = pointerInput(guard) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        guard.pressBegan()
        try {
            // The click comes in the Main pass of the release: the press ends after it.
            do {
                val event = awaitPointerEvent(PointerEventPass.Final)
            } while (event.changes.any { it.pressed })
        } finally {
            guard.pressEnded()
        }
    }
}

/** [place] shows [control] from this composition on. */
@Composable
internal fun PressGuard.Shows(place: String, control: Any, kind: PressGuard.Kind = PressGuard.Kind.Run) = SideEffect { shows(place, control, kind) }
