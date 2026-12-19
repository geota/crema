package coffee.crema.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ui.DoseStepperAction
import coffee.crema.ui.DoseStepperLine

/** The Dose stepper's "Weighed" / "Typed" badge (#665, DoseStates). */
@Composable
fun DoseStepperBadge(text: String, modifier: Modifier = Modifier) {
    Text(
        text.uppercase(),
        style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.5.sp, letterSpacing = 0.6.sp, fontWeight = FontWeight.SemiBold),
        color = MaterialTheme.colorScheme.onPrimaryContainer,
        maxLines = 1,
        modifier = modifier.clip(RoundedCornerShape(5.dp)).background(MaterialTheme.colorScheme.primaryContainer)
            .padding(horizontal = 6.dp, vertical = 2.dp).testTag("dose-badge"),
    )
}

/** The line under the Dose stepper and its one action (#665, DoseStates). */
@Composable
fun DoseStepperFooter(line: DoseStepperLine, onAction: (DoseStepperAction) -> Unit, modifier: Modifier = Modifier) {
    val text = line.line ?: return
    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            text,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.testTag("dose-line"),
        )
        line.action?.let { a ->
            Text(
                a.label,
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.clip(RoundedCornerShape(6.dp)).clickable { onAction(a) }
                    .padding(vertical = 4.dp).testTag("dose-action"),
            )
        }
    }
}

/**
 * Under Brew's Dose | Grind cell: a bag pick's grinder apply in the core's
 * words (grind-by-weight GW3), "…" while pending, the warning colour when it
 * failed, and Undo when the core offers it. Nothing without a note.
 */
@Composable
fun GrinderApplyFooter(note: coffee.crema.ui.GrinderApplyNote?, onUndo: () -> Unit, modifier: Modifier = Modifier) {
    note ?: return
    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            note.message + if (note.pending) "…" else "",
            style = MaterialTheme.typography.bodySmall,
            color = if (note.failed) warningColor() else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.testTag("grinder-apply-line"),
        )
        if (note.canUndo) {
            Text(
                "Undo",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.clip(RoundedCornerShape(6.dp)).clickable(onClick = onUndo)
                    .padding(vertical = 4.dp).testTag("grinder-apply-undo"),
            )
        }
    }
}
