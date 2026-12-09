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
import coffee.crema.ui.scaleAssignmentIdle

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

/** Only the newly selected device can be confirmed. The other role is read-only. */
@Composable
internal fun ScaleIdentificationDialog(
    selection: coffee.crema.ui.ScaleIdentification,
    ui: coffee.crema.ui.MainUiState,
    selectedG: Float?,
    ready: Boolean,
    cupG: Float?,
    doseG: Float?,
    onConfirm: () -> Unit,
    onCancel: () -> Unit,
) {
    val cup = selection.role == ScaleRole.Cup
    val role = if (cup) "Brew scale" else "Dose scale"
    val otherRole = if (cup) "Dose scale" else "Brew scale"
    val otherG = if (cup) doseG else cupG
    val selectedBaseline = androidx.compose.runtime.remember(selection, ready) { selectedG }
    val otherBaseline = androidx.compose.runtime.remember(selection) { otherG }
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text("Identify your $role") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Put something on the intended $role. Confirm only if the newly selected scale is the one that moves.")
                IdentificationReading("$role · Selected", selection.name, selection.address, selectedG, selectedBaseline, ui.weightUnit)
                IdentificationReading("$otherRole · Already assigned", selection.otherName, selection.otherAddress, otherG, otherBaseline, ui.weightUnit)
                if (!ready) Text("Waiting for the selected scale…")
            }
        },
        confirmButton = { CremaButton(onClick = onConfirm, enabled = ready && selectedG != null && ui.scaleAssignmentIdle(), label = "Confirm $role") },
        dismissButton = { CremaButton(onClick = onCancel, variant = CremaButtonVariant.Text, label = "Cancel") },
    )
}

@Composable
private fun IdentificationReading(role: String, name: String?, address: String?, current: Float?, baseline: Float?, unit: String) {
    // The readings are informational, never an automatic assignment decision.
    val moved = current != null && baseline != null && kotlin.math.abs(current - baseline) >= 1f
    Column {
        Text(role, style = MaterialTheme.typography.labelMedium)
        Text(scaleLabel(name, address))
        Text(current?.let { coffee.crema.ui.convertWeight(it, unit).let { w -> "${w.value} ${w.unit}" } } ?: "—",
            color = if (moved) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
        if (moved) Text("Weight changed", color = MaterialTheme.colorScheme.primary)
    }
}
