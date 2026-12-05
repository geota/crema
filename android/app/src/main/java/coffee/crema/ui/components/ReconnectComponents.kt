package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.ble.ReconnectOutcome
import coffee.crema.diag.ReconnectTimelines
import coffee.crema.ui.theme.JetBrainsMono

/**
 * The compact "Retry now" pill shown beside a reconnecting device's status —
 * the device rows (phone sheet, tablet tiles) and the Settings machine /
 * scale sections. A tap kicks that device's reconnect immediately (trigger
 * `user-retry`). 40 dp tall so it stays a comfortable touch target.
 */
@Composable
fun RetryNowPill(onRetry: () -> Unit, modifier: Modifier = Modifier) {
    Surface(
        onClick = onRetry,
        shape = RoundedCornerShape(999.dp),
        color = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
        modifier = modifier.heightIn(min = 32.dp).semantics { role = Role.Button },
    ) {
        Row(
            Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            PhIcon("arrows-clockwise", sizeDp = 14)
            Text(
                "Retry now",
                style = MaterialTheme.typography.labelLarge.copy(fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold),
                maxLines = 1,
            )
        }
    }
}

/**
 * A "Reconnecting to the <device>…  [Retry now]" strip for the Settings
 * sections, where the hero card only knows connected / not connected.
 */
@Composable
fun ReconnectingNotice(device: String, onRetry: () -> Unit, modifier: Modifier = Modifier) {
    Surface(
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
        modifier = modifier.fillMaxWidth(),
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            PhIcon("bluetooth", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                "Reconnecting to the $device…",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            RetryNowPill(onRetry)
        }
    }
}

/**
 * Settings → Advanced: the last reconnects, one per row, newest first — the
 * trigger, how long until READY, and where the time went phase by phase.
 * The same lines are in "Copy diagnostics".
 */
@Composable
fun ReconnectTimelineList(modifier: Modifier = Modifier) {
    val timelines by ReconnectTimelines.recorder.timelines.collectAsStateWithLifecycle()
    Column(modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            "Reconnects",
            style = MaterialTheme.typography.titleSmall,
            color = MaterialTheme.colorScheme.onSurface,
        )
        Text(
            "The last ${ReconnectTimelines.recorder.capacity} reconnects: what started each one and how long every step took.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (timelines.isEmpty()) {
            Text(
                "No reconnects yet.",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        timelines.forEach { t ->
            val at = android.text.format.DateFormat.format("HH:mm:ss", t.startedWallMs)
            Text(
                "$at  ${t.compactLine()}",
                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 10.sp),
                color = if (t.outcome == ReconnectOutcome.READY || t.outcome == ReconnectOutcome.IN_PROGRESS) {
                    MaterialTheme.colorScheme.onSurfaceVariant
                } else {
                    MaterialTheme.colorScheme.error
                },
            )
        }
    }
}

/** The "Keep connected in the background" hint, shared by both shells. */
const val KEEP_CONNECTED_HINT =
    "Keeps the DE1 connected with the screen off while this device is charging, and reconnects after a power cut. Default on for tablets."

/**
 * The Forget dialog's words for [kind], from the core (`forget_device_text`,
 * #618): web shows the same title, body and button. A failed call keeps
 * the same words.
 */
fun forgetDeviceText(
    kind: coffee.crema.core.ForgetKind,
    core: (String) -> String = { coffee.crema.core.forgetDeviceTextJson(it) },
): coffee.crema.core.ForgetDeviceText {
    val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
    return runCatching {
        json.decodeFromString(
            coffee.crema.core.ForgetDeviceText.serializer(),
            core(json.encodeToString(coffee.crema.core.ForgetDeviceInput.serializer(), coffee.crema.core.ForgetDeviceInput(kind))),
        )
    }.getOrElse {
        val what = if (kind == coffee.crema.core.ForgetKind.De1) "DE1" else "scale"
        coffee.crema.core.ForgetDeviceText(
            "Forget this $what?",
            "Crema disconnects it and stops reconnecting it. To use it again, connect it from the device list.",
            "Forget $what",
            coffee.crema.core.ConfirmLevel.Ask,
        )
    }
}

/**
 * The remembered device and a way to forget it — the one reconnect control
 * (de1app / Decenza keep a saved address and always reconnect; Decenza has a
 * per-device Forget). A remembered device reconnects after a dropout and when
 * Crema starts; Forget asks, then clears it (and any Android "nearby"
 * association) and disconnects, so the next connect searches again (#618).
 */
@Composable
fun RememberedDeviceRow(
    device: String,
    remembered: Boolean,
    onForget: () -> Unit,
    last: Boolean = false,
) {
    CremaSettingsRow(
        "Remembered $device",
        if (remembered) {
            "Crema reconnects to this $device automatically after a dropout and when it starts."
        } else {
            "None — connect a $device and Crema remembers it."
        },
        last = last,
    ) {
        if (remembered) {
            CremaButton(onClick = onForget, variant = CremaButtonVariant.Text, danger = true, label = "Forget")
        }
    }
}

/** The caveat amber: web's `--warning` (#DBA764 on dark, #8C5A12 on light).
 *  Also a link that is coming up or coming back (the grinder's status dot). */
@Composable
fun warningColor(): Color =
    if (MaterialTheme.colorScheme.background.luminance() < 0.5f) Color(0xFFDBA764) else Color(0xFF8C5A12)
