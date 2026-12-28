package coffee.crema.ui.components

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import coffee.crema.ui.WaterPourText

/** Under a pour's bar: a timed pour's water, and what to know about the number. */
@Composable
fun WaterPourLines(water: WaterPourText) {
    val style = MaterialTheme.typography.bodySmall
    water.beside?.let { Text(it.replaceFirstChar(Char::uppercase), style = style, color = MaterialTheme.colorScheme.onSurfaceVariant) }
    water.status?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, style = style, color = warningColor()) }
}
