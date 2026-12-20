package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import coffee.crema.ui.MainUiState
import coffee.crema.ui.remoteHubLabel

/** "Remote · ‹hub›" over Brew's picker on a remote (designs/recipes/picker.html): what it lists is the hub's. */
@Composable
internal fun RemotePickerCaption(ui: MainUiState, modifier: Modifier = Modifier) {
    Row(modifier.testTag("picker-remote"), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        PhIcon("devices", sizeDp = 14, tint = MaterialTheme.colorScheme.onSurfaceVariant, contentDescription = null)
        Eyebrow("Remote · ${ui.remoteHubLabel()}")
    }
}
