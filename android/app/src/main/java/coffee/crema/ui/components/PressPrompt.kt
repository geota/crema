package coffee.crema.ui.components

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coffee.crema.core.PressPrompt

/*
 * The group-head prompt (#653, #808): on a DE1 that starts flows only from its
 * group head, a tap sends the request, which lights the matching button
 * there, and Brew draws the core's "Press **Espresso** on the group head" in
 * that button's place. A tap on the prompt cancels. It pulses only when a
 * press would work (the core's `live`); otherwise it is static and shows the
 * core's reason (heating, asleep).
 */

/** Test tag on every drawn prompt. */
const val PRESS_PROMPT_TAG = "press-prompt"

/** The prompt's sentence with the button's name in bold. */
fun pressPromptText(prompt: PressPrompt): AnnotatedString = buildAnnotatedString {
    val at = if (prompt.button.isEmpty()) -1 else prompt.message.indexOf(prompt.button)
    if (at < 0) {
        append(prompt.message)
    } else {
        append(prompt.message.substring(0, at))
        pushStyle(SpanStyle(fontWeight = FontWeight.Bold))
        append(prompt.button)
        pop()
        append(prompt.message.substring(at + prompt.button.length))
    }
}

/** A slow pulse while [live]; static otherwise. */
@Composable
fun Modifier.pressPulse(live: Boolean): Modifier {
    if (!live) return this
    val pulse = rememberInfiniteTransition(label = "press-pulse")
    val a by pulse.animateFloat(
        initialValue = 1f,
        targetValue = 0.55f,
        animationSpec = infiniteRepeatable(tween(900), RepeatMode.Reverse),
        label = "press-pulse-alpha",
    )
    return this.alpha(a)
}

/**
 * The prompt's content for a slot: the sentence, and the reason underneath
 * when a press won't work yet. Marked with [PRESS_PROMPT_TAG] and the
 * sentence as its description.
 */
@Composable
fun PressPromptContent(
    prompt: PressPrompt,
    style: TextStyle,
    color: Color,
    modifier: Modifier = Modifier,
    reasonStyle: TextStyle = MaterialTheme.typography.labelSmall,
) {
    Column(
        modifier
            .testTag(PRESS_PROMPT_TAG)
            .semantics { contentDescription = prompt.message }
            .pressPulse(prompt.live),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Text(
            pressPromptText(prompt),
            style = style,
            color = color,
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        prompt.reason?.let {
            Text(it, style = reasonStyle, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
    }
}

/** The prompt in the Coffee slot: an outlined pill (the press belongs on the
 *  machine); a tap cancels the start ([onCancel]). */
@Composable
fun PressPromptPill(
    prompt: PressPrompt,
    modifier: Modifier = Modifier,
    style: TextStyle = MaterialTheme.typography.titleSmall,
    onCancel: () -> Unit,
) {
    val shape = RoundedCornerShape(999.dp)
    Column(
        modifier
            .clip(shape)
            .border(1.5.dp, MaterialTheme.colorScheme.primary, shape)
            .clickable(onClickLabel = "Cancel", onClick = onCancel)
            .padding(horizontal = 18.dp, vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        PressPromptContent(prompt, style, MaterialTheme.colorScheme.onSurface)
    }
}
