package coffee.crema.ui.brewlog

import android.os.SystemClock
import android.view.ViewConfiguration
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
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
 * Each finger is its own press: one still down from before a Start appeared
 * holds that Start back until it lifts, and no finger's release speaks for
 * another's.
 *
 * It is the session's, not a button's, so drawing another button in the same
 * place doesn't reset it. [watchPresses] tells it when each press begins and
 * ends; a click with none (a keyboard, TalkBack) is a press of that moment.
 */
class PressGuard(private val clock: () -> Long = SystemClock::elapsedRealtime) {
    /** A button of a run under way (or its Stop), a recipe's Start at rest, or one that is no recipe's. */
    enum class Kind { Run, Rest, Other }

    /** [from]: when it began to wait, its appearance or the end of the last press from before it. */
    private class Place(val control: Any, val kind: Kind, val appearedAt: Long, val replaced: Boolean, var from: Long = appearedAt)

    private val places = HashMap<String, Place>()

    /** When each finger that is down went down. */
    private val downAt = HashMap<Any, Long>()

    /** Those lifting now, whose click is on its way. */
    private val lifting = HashSet<Any>()
    private var lastUpAt: Long? = null

    /** [place] shows [control] now. Picking another recipe swaps one Start at rest for another: no press was meant for the first. */
    fun shows(place: String, control: Any, kind: Kind = Kind.Run) {
        val was = places[place]
        if (was?.control == control) return
        places[place] = Place(control, kind, clock(), replaced = was?.kind == Kind.Run || was?.kind == Kind.Rest && kind == Kind.Run)
    }

    fun pressBegan(finger: Any) { downAt[finger] = clock() }

    /** [finger] lifts: a click before its [pressEnded] is its own. */
    fun pressLifts(finger: Any) { if (finger in downAt) lifting += finger }

    fun pressEnded(finger: Any) {
        lifting -= finger
        val began = downAt.remove(finger) ?: return
        val now = clock()
        lastUpAt = now
        // It began on what stood there before: the new one waits from its end.
        places.values.forEach { if (began <= it.appearedAt) it.from = now }
    }

    /** Whether the click now handled counts; [starts]: it can start the DE1. */
    fun takes(place: String, starts: Boolean): Boolean {
        val own = lifting.mapNotNull { downAt[it] }.minOrNull()
        val began = own ?: clock()
        if (lastUpAt?.let { began - it < ViewConfiguration.getDoubleTapTimeout() } == true) return false
        val at = places[place]
        if (at?.replaced == true) {
            // Pressed on what stood here before.
            if (own != null && own < at.appearedAt) return false
            if (starts && (began - at.from < START_AFTER_MS || downAt.values.any { it <= at.appearedAt })) return false
        }
        // With no press of its own to end, this is it.
        if (own == null) lastUpAt = began
        return true
    }
}

/** Tells [guard] when each finger's press inside begins and ends, ahead of the buttons; takes nothing. */
internal fun Modifier.watchPresses(guard: PressGuard): Modifier = pointerInput(guard) {
    val area = Any()
    val down = HashSet<PointerId>()
    try {
        awaitPointerEventScope {
            while (true) {
                awaitPointerEvent(PointerEventPass.Initial).changes.forEach {
                    if (it.pressed && down.add(it.id)) guard.pressBegan(area to it.id)
                    if (!it.pressed && it.id in down) guard.pressLifts(area to it.id)
                }
                // The click comes in the Main pass of the release: the press ends after it.
                awaitPointerEvent(PointerEventPass.Final).changes.forEach {
                    if (!it.pressed && down.remove(it.id)) guard.pressEnded(area to it.id)
                }
            }
        }
    } finally {
        down.forEach { guard.pressEnded(area to it) }
    }
}

/** [place] shows [control] from this composition on. */
@Composable
internal fun PressGuard.Shows(place: String, control: Any, kind: PressGuard.Kind = PressGuard.Kind.Run) = SideEffect { shows(place, control, kind) }
