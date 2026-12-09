package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import coffee.crema.core.ScaleRole
import coffee.crema.ui.ScalePairing

/** The same explicit chooser for either role, hosted above the phone Devices
 * sheet and the other scale connection entry points. */
@Composable
internal fun ScalePairingDialog(
    state: ScalePairing.State,
    onChoose: (String) -> Unit,
    onRetry: () -> Unit,
    onCancel: () -> Unit,
) {
    val role = if (state.role == ScaleRole.Cup) "brew scale" else "dose scale"
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text("Pair $role") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Choose the scale you want to use. Scales assigned to the other role cannot be selected.")
                if (state.scanning) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                        Text("Looking for nearby scales…", style = MaterialTheme.typography.bodyMedium)
                    }
                } else if (state.candidates.isEmpty() && state.message == null) {
                    Text("No available scales found. Turn on your scale and try again.")
                }
                state.message?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 280.dp)) {
                    items(state.candidates, key = { it.address.uppercase() }) { candidate ->
                        val label = scaleLabel(candidate.name, candidate.address)
                        val duplicate = state.candidates.count { scaleLabel(it.name, it.address) == label } > 1
                        TextButton(onClick = { onChoose(candidate.address) }, enabled = candidate.available, modifier = Modifier.fillMaxWidth()) {
                            Column {
                                Text(if (duplicate) "${candidate.name} · ${candidate.address}" else label)
                                if (!candidate.available) Text(candidate.unavailableReason ?: "Unavailable right now", style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            if (!state.scanning) CremaButton(onClick = onRetry, label = "Scan again")
        },
        dismissButton = { CremaButton(onClick = onCancel, variant = CremaButtonVariant.Text, label = "Cancel") },
    )
}
