package coffee.crema.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.core.ShotStep
import coffee.crema.core.StepTint
import coffee.crema.ui.theme.CremaTelemetryColors
import coffee.crema.ui.theme.CremaTheme

/** The colour of what ended a step: its line's on the chart, or null for the text's own. */
internal fun StepTint.color(tel: CremaTelemetryColors): Color? = when (this) {
    StepTint.Pressure -> tel.pressure
    StepTint.Flow -> tel.flow
    StepTint.Weight -> tel.weight
    StepTint.Plain -> null
}

/**
 * [color] for small text on a card of [surface], at 4.5:1 or more: the
 * lighter of each pair in the dark theme. The palette has none dark enough
 * for the paper theme, so there it is null, the text's own.
 */
internal fun StepTint.textColor(tel: CremaTelemetryColors, surface: Color): Color? = when {
    surface.luminance() > 0.5f -> null
    this == StepTint.Pressure -> tel.pressure2
    this == StepTint.Flow -> tel.flow2
    else -> color(tel)
}

/**
 * What ended each step of a stored shot, below its Shot quality: a step per
 * row with its time, the core's words for how it ended (none when the core
 * can't tell) and its average pressure and flow. The core decides and words
 * all of it (`de1_domain::step_endings`).
 */
@Composable
fun StepsCard(steps: List<ShotStep>, modifier: Modifier = Modifier) {
    val tel = CremaTheme.telemetry
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val number = CremaTheme.readout.readoutSm
    CremaCard(modifier.fillMaxWidth().testTag("steps-card")) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
            Eyebrow("Steps")
            steps.forEachIndexed { i, step ->
                if (i > 0) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                Column(Modifier.padding(vertical = 7.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text(
                            step.name,
                            modifier = Modifier.weight(1f).alignByBaseline(),
                            style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold),
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                        Text(
                            step.time,
                            modifier = Modifier.alignByBaseline(),
                            style = number.copy(fontSize = 12.sp, lineHeight = 16.sp),
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Row(
                            Modifier.weight(1f),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            step.long?.let {
                                Box(Modifier.size(7.dp).clip(CircleShape).background(step.tint.color(tel) ?: muted))
                                Text(it, style = MaterialTheme.typography.bodySmall, color = muted)
                            }
                        }
                        Text(
                            step.averages,
                            style = number.copy(fontSize = 11.sp, lineHeight = 16.sp),
                            color = muted,
                        )
                    }
                }
            }
        }
    }
}
