package coffee.crema.ui.components

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput

/**
 * What a Brew mode button showed when a press began (X60): whether it showed
 * its run's Stop. A run can end, or start at the group head, between the
 * touch and the release; the release acts on what the person saw.
 *
 * The rule: what the button showed is saved
 * when a press begins and used only by the click that ends that same press.
 * A press that is cancelled (dragged off and released, or taken by a scroll)
 * leaves nothing behind. A click with no press of its own (a keyboard or an
 * accessibility action) acts on what the button shows at that moment.
 */
class PressShown internal constructor() {
    /** What the button shows now. */
    internal var showsStop: Boolean = false

    /** What the press now being released showed when it began; set only
     *  while that release is handled, so only its click reads it. */
    internal var ending: Boolean? = null

    /** What this click acts on. */
    fun take(): Boolean = ending ?: showsStop
}

/** A [PressShown] for a button that shows its run's Stop when [showsStop]. */
@Composable
fun rememberPressShown(showsStop: Boolean): PressShown =
    remember { PressShown() }.also { it.showsStop = showsStop }

/**
 * Saves what [shown]'s button shows when each press begins, for the click
 * that ends it. It reads the pointer ahead of the button's own handling
 * (the Initial pass) and consumes nothing; put it ahead of the `clickable`
 * in the chain. The button's click runs in the Main pass of the release;
 * by the Final pass the press is over and nothing is kept.
 */
fun Modifier.recordPressShown(shown: PressShown): Modifier = pointerInput(shown) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        val atDown = shown.showsStop
        // null: the press was cancelled (out of the button, or consumed), and no click ends it.
        if (waitForUpOrCancellation(pass = PointerEventPass.Initial) != null) {
            shown.ending = atDown
            try {
                awaitPointerEvent(PointerEventPass.Final)
            } finally {
                shown.ending = null
            }
        }
    }
}
