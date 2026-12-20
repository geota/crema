package coffee.crema.ui.components

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput

/**
 * What a Brew mode button showed when it was touched (X60): whether it
 * showed its run's Stop. A run can end, or start at the group head, between
 * the touch and the release; the tap acts on what the person saw. A click
 * with no touch (a keyboard or an accessibility action) acts on what the
 * button shows now.
 */
class PressShown internal constructor() {
    /** What the button shows now. */
    internal var showsStop: Boolean = false

    /** What it showed at the last touch-down, until a tap takes it. */
    internal var atDown: Boolean? = null

    /** What this tap acts on; the touch-down's is used once. */
    fun take(): Boolean = (atDown ?: showsStop).also { atDown = null }
}

/** A [PressShown] for a button that shows its run's Stop when [showsStop]. */
@Composable
fun rememberPressShown(showsStop: Boolean): PressShown =
    remember { PressShown() }.also { it.showsStop = showsStop }

/**
 * Records what [shown]'s button shows at each touch-down. It reads the
 * down before the button's own click handling and consumes nothing; put it
 * ahead of the `clickable` in the chain.
 */
fun Modifier.recordPressShown(shown: PressShown): Modifier = pointerInput(shown) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        shown.atDown = shown.showsStop
    }
}
