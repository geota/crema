package coffee.crema.ui.components

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coffee.crema.ui.ScaleButtonPill
import coffee.crema.ui.ScaleButtonPillTone
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.delay

/*
 * The scale-button pill (ButtonToasts / ButtonFeedback boards): what a press
 * of the scale's own button did, dropped from the top over whatever screen is
 * open. 2.5 s, 6 s with a button ([ScaleButtonPill.durationMs], stretched by
 * the accessibility timeout); one at a time, the newest replaces the last.
 * A polite live region, so a screen reader reads it as a status.
 */

/** Host the [pill] at the top centre of the root box; null hides it. */
@Composable
fun BoxScope.ScaleButtonPillHost(
    pill: ScaleButtonPill?,
    onAction: (ScaleButtonPill) -> Unit,
    onDismiss: (Long) -> Unit,
) {
    // The last pill stays drawn while it slides away.
    var last by remember { mutableStateOf(pill) }
    SideEffect { if (pill != null) last = pill }
    val shown = pill ?: last
    val a11y = LocalAccessibilityManager.current
    if (pill != null) {
        LaunchedEffect(pill.seq) {
            val ms = a11y?.calculateRecommendedTimeoutMillis(
                pill.durationMs,
                containsIcons = true,
                containsText = true,
                containsControls = pill.action != null,
            ) ?: pill.durationMs
            delay(ms)
            onDismiss(pill.seq)
        }
    }
    AnimatedVisibility(
        visible = pill != null,
        modifier = Modifier.align(Alignment.TopCenter).statusBarsPadding().padding(top = 12.dp, start = 16.dp, end = 16.dp),
        enter = slideInVertically { -it } + fadeIn(),
        exit = slideOutVertically { -it } + fadeOut(),
    ) {
        shown?.let { ScaleButtonPillCard(it, onAction) }
    }
}

/** One pill: an icon by tone, the core's sentence over which button, and at most one copper action. */
@Composable
internal fun ScaleButtonPillCard(pill: ScaleButtonPill, onAction: (ScaleButtonPill) -> Unit) {
    val tel = CremaTheme.telemetry
    val copper = MaterialTheme.colorScheme.primary
    val (icon, tint) = when (pill.tone) {
        ScaleButtonPillTone.Done -> "check-circle" to tel.success
        ScaleButtonPillTone.Refused -> "warning" to MaterialTheme.colorScheme.error
        ScaleButtonPillTone.Unmapped -> "info" to copper
    }
    val shape = RoundedCornerShape(999.dp)
    Surface(
        shape = shape,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
        shadowElevation = 8.dp,
        modifier = Modifier
            .widthIn(max = 520.dp)
            .semantics { liveRegion = LiveRegionMode.Polite }
            .testTag("scale-button-pill"),
    ) {
        Row(
            Modifier.heightIn(min = 48.dp).padding(start = 16.dp, end = if (pill.action == null) 20.dp else 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            PhIcon(icon, sizeDp = 18, tint = tint, contentDescription = null)
            Column(Modifier.padding(vertical = 6.dp)) {
                Text(
                    pill.title,
                    style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold),
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    pill.detail,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
            pill.action?.let { action ->
                Box(
                    Modifier
                        .heightIn(min = 40.dp)
                        .clip(shape)
                        .clickable(role = Role.Button) { onAction(pill) }
                        .padding(horizontal = 14.dp)
                        .testTag("scale-button-pill-action"),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        action.label,
                        style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold),
                        color = copper,
                    )
                }
            }
        }
    }
}
