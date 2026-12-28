package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
    coffee.crema.ui.brewlog.CoversBrew()
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text("Pair $role") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Choose the scale you want to use. Scales assigned to the other role cannot be selected.")
                Column(Modifier.heightIn(max = 320.dp).verticalScroll(rememberScrollState())) {
                    ScaleChooserList(state, onChoose, onRetry, onCancel, inline = false)
                }
            }
        },
        confirmButton = {
            if (!state.scanning) CremaButton(onClick = onRetry, label = "Scan again")
        },
        dismissButton = { CremaButton(onClick = onCancel, variant = CremaButtonVariant.Text, label = "Cancel") },
    )
}
