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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.theme.CremaTheme

/* The recipe runner's big buttons, and its step's progress track. */

/** Brew's Stop, the one look for every foot. */
internal val StopContainer = Color(0xFFD26456)
internal val StopContent = Color(0xFF2A0B07)

/** Start: the Coffee button's shape and size, in the recipe's method glyph. */
@Composable
internal fun StartBrewButton(
    icon: String,
    enabled: Boolean,
    modifier: Modifier,
    label: String,
    tag: String,
    container: Color = MaterialTheme.colorScheme.primary,
    content: Color = MaterialTheme.colorScheme.onPrimary,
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
            PhIcon(icon, sizeDp = 20, tint = content, contentDescription = null)
            Text(label, style = MaterialTheme.typography.titleMedium.copy(fontSize = 16.sp, fontWeight = FontWeight.SemiBold))
        }
    }
}

@Composable
internal fun PillAction(icon: String, label: String, tag: String, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(999.dp),
        color = MaterialTheme.colorScheme.primary,
        contentColor = MaterialTheme.colorScheme.onPrimary,
        modifier = Modifier.height(56.dp).clip(RoundedCornerShape(999.dp)).testTag(tag),
    ) {
        Row(
            Modifier.padding(horizontal = 22.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            PhIcon(icon, sizeDp = 20, tint = MaterialTheme.colorScheme.onPrimary, contentDescription = null)
            Text(label, style = MaterialTheme.typography.titleMedium.copy(fontSize = 16.sp, fontWeight = FontWeight.SemiBold))
        }
    }
}

@Composable
internal fun ProgressTrack(fraction: Float) {
    Box(
        Modifier.fillMaxWidth().height(6.dp)
            .background(MaterialTheme.colorScheme.surfaceContainerHighest, RoundedCornerShape(999.dp)),
    ) {
        if (fraction > 0f) {
            Box(
                Modifier.fillMaxWidth(fraction).height(6.dp)
                    .background(CremaTheme.telemetry.weight, RoundedCornerShape(999.dp)),
            )
        }
    }
}
