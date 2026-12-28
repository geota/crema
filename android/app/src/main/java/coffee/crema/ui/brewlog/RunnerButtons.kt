package coffee.crema.ui.brewlog

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ui.components.PhIcon

/* The recipe runner's big button, and the lead card's bar. */

/** Brew's Stop, the one look for every foot. */
internal val StopContainer = Color(0xFFD26456)
internal val StopContent = Color(0xFF2A0B07)

/** Start: the Coffee button's shape and size, in the recipe's method glyph; the foot's other buttons too. */
@Composable
internal fun StartBrewButton(
    icon: String?,
    enabled: Boolean,
    modifier: Modifier,
    label: String,
    tag: String,
    container: Color = MaterialTheme.colorScheme.primary,
    content: Color = MaterialTheme.colorScheme.onPrimary,
    /** At least as wide as with this label: what stands beside it doesn't move as the two swap. */
    fits: String? = null,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        enabled = enabled,
        shape = RoundedCornerShape(999.dp),
        color = if (enabled) container else container.copy(alpha = 0.4f),
        contentColor = content,
        modifier = modifier.height(56.dp).testTag(tag),
    ) {
        Row(
            Modifier.padding(horizontal = 24.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
        ) {
            if (icon != null) PhIcon(icon, sizeDp = 20, tint = content, contentDescription = null)
            val style = MaterialTheme.typography.titleMedium.copy(fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            Box(contentAlignment = Alignment.Center) {
                if (fits != null) Text(fits, Modifier.alpha(0f).clearAndSetSemantics {}, style = style, maxLines = 1)
                Text(label, style = style, maxLines = 1)
            }
        }
    }
}

/** A thin bar for how far along something is, in its measure's [color]. */
@Composable
internal fun ProgressTrack(fraction: Float, color: Color, modifier: Modifier = Modifier) {
    Box(
        modifier.fillMaxWidth().height(6.dp)
            .background(MaterialTheme.colorScheme.surfaceContainerHighest, RoundedCornerShape(999.dp)),
    ) {
        if (fraction > 0f) Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).height(6.dp).background(color, RoundedCornerShape(999.dp)))
    }
}
