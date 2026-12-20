package coffee.crema.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ble.ThermometerBleManager
import coffee.crema.core.ProbeSource
import coffee.crema.ui.HeatingAmber
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.formatTempCompact
import coffee.crema.ui.milkTempText
import coffee.crema.ui.probe
import coffee.crema.ui.probeAllowed
import coffee.crema.ui.probeAsks
import coffee.crema.ui.probeAtGroupHead
import coffee.crema.ui.probeCueOnly
import coffee.crema.ui.probeLine
import coffee.crema.ui.probeName
import coffee.crema.ui.probeStopAtC
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono

/*
 * The milk probe's own screens (#857), as drawn in
 * planning/designs/milk-probe/milk-probe.html: the question on the first
 * connect, Devices' Milk probe tab, and its line on the Steam card.
 */

@Composable
internal fun AlphaPill() = CremaSettingsPill("Alpha")

/**
 * Asked once, the first time a milk probe reads: may it stop the steam? Until
 * a yes the timer does. Closing it counts as "Only show the temperature"; the
 * dot on Brew's Steam card changes it later.
 */
@Composable
fun ProbeFirstSheet(ui: MainUiState, wide: Boolean, onAllow: (Boolean) -> Unit) {
    if (!ui.probeAsks) return
    val at = formatTempCompact(ui.probeStopAtC, ui.tempUnit)
    SteamSheetFrame("${probeName(ui.probe?.source)} is connected", wide, "probe-first", onClose = { onAllow(false) }) {
        Column(Modifier.padding(horizontal = 20.dp).padding(bottom = 20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Milk probe", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                if (ui.probeAtGroupHead) "Crema can say “Stop now” when the probe reads your temperature, $at to start with. You stop it at the group head. The steam timer stays on as a backstop."
                else "Crema can stop steam when the probe reads your temperature, $at to start with. The steam timer stays on as a backstop.",
                style = MaterialTheme.typography.bodyLarge,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AlphaPill()
                Text("Nobody has tried this on a real probe yet. Stay by the machine, ready to stop it yourself.", style = MaterialTheme.typography.bodyMedium)
            }
            CremaButton({ onAllow(true) }, Modifier.fillMaxWidth(), label = if (ui.probeAtGroupHead) "Say when to stop" else "Stop steam with the probe")
            CremaButton({ onAllow(false) }, Modifier.fillMaxWidth(), CremaButtonVariant.Outlined, label = "Only show the temperature")
            ProbeText("You can change this on Brew’s Steam card.")
        }
    }
}

/** Devices' Milk probe tab. [onConnect] takes "probe" (connect or disconnect), "retry-probe" and "forget-probe". */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MilkProbeCard(ui: MainUiState, onConnect: (String) -> Unit, modifier: Modifier = Modifier) {
    val link = ui.thermometer
    val view = ui.probe
    val remote = ui.mirror != null
    val wired = view?.source == ProbeSource.BengleWired
    val connected = link.link == ThermometerBleManager.State.READY
    val problem = link.problem?.text.takeIf { !connected && !link.comingUp }
    Surface(
        modifier.widthIn(max = 560.dp).fillMaxWidth().testTag("milk-probe-card"),
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Milk probe", style = MaterialTheme.typography.titleSmall)
                AlphaPill()
                if (!remote || wired) Text(
                    if (wired) "Plugged in" else link.status, Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
                    style = MaterialTheme.typography.bodySmall, textAlign = androidx.compose.ui.text.style.TextAlign.End,
                    color = if (wired || connected) CremaTheme.telemetry.success else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (wired || connected || remote && view != null) {
                Text(probeName(view?.source, link.name), style = MaterialTheme.typography.titleMedium)
                Row(horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                    ProbeFact("Milk", milkTempText(view?.milkC, ui.tempUnit))
                    ProbeFact("Steam", if (!ui.probeAllowed) "Not stopped" else "${if (ui.probeCueOnly) "Says when at" else "Stops at"} ${formatTempCompact(ui.probeStopAtC, ui.tempUnit)}")
                    view?.batteryPct?.let { ProbeFact("Battery", "$it%") }
                }
                ProbeText(
                    if (wired && ui.probeAllowed) "The Bengle reads it and stops steam itself."
                    else if (remote) "The hub has the probe. Change it there."
                    else "Set the temperature on Brew’s Steam card. Not tested on a real probe yet.",
                )
            } else if (remote) ProbeText("The hub connects the milk probe. Connect it there.")
            else if (problem != null) Text(problem, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.bodySmall, color = HeatingAmber)
            else if (!link.comingUp) {
                ProbeText("Crema can read a Decent Temp or a MEATER, and stop steam when the milk is hot enough. Not tested on a real one yet.")
                ProbeText("Turn it on and close its maker’s app, then connect.")
            }
            if (!wired && !remote) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (connected || link.comingUp) {
                    if (link.reconnecting) CremaButton({ onConnect("retry-probe") }, variant = CremaButtonVariant.Text, label = "Retry now")
                    CremaButton({ onConnect("probe") }, variant = CremaButtonVariant.Outlined, label = "Disconnect")
                } else CremaButton({ onConnect("probe") }, variant = CremaButtonVariant.Tonal, icon = "bluetooth", enabled = ui.bluetoothOn, label = if (problem != null) "Try again" else "Connect")
                if (ui.rememberedThermometerAddress != null) CremaButton({ onConnect("forget-probe") }, variant = CremaButtonVariant.Text, label = "Forget")
            }
        }
    }
}

@Composable
private fun ProbeFact(label: String, value: String) = Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
    Eyebrow(label)
    Text(value, style = TextStyle(fontFamily = JetBrainsMono, fontSize = 15.sp, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum"), color = MaterialTheme.colorScheme.onSurface)
}

@Composable
private fun ProbeText(text: String) = Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

/** What the Quick Controls' Steam stepper needs of the probe; none with no probe. */
class SteamProbeControls(
    /** "Stop at" is in charge of the next steam. */
    val on: Boolean,
    /** Crema can only say when: Time stays, and Change shows Stop at. */
    val cueOnly: Boolean,
    val allowed: Boolean,
    val stopAtC: Float,
    val onAllow: (Boolean) -> Unit,
    val onStopAt: (Float) -> Unit,
) {
    /** Stop at stands in for Time; [changing]: the stepper shows the number that isn't in charge. */
    fun stopAt(changing: Boolean): Boolean = if (on) !changing else cueOnly && changing

    companion object {
        val PRESETS = listOf(50.0, 55.0, 60.0, 65.0, 70.0)
    }
}

internal fun MainUiState.steamProbeControls(vm: MainViewModel): SteamProbeControls? = probe?.let {
    SteamProbeControls(
        on = probeAllowed && !probeCueOnly, cueOnly = probeCueOnly, allowed = probeAllowed, stopAtC = probeStopAtC,
        onAllow = vm.milkStop::allow, onStopAt = vm.milkStop::stopAt,
    )
}

/**
 * Under the Steam card's stepper while a milk probe reads: the milk's
 * temperature, and what stops the next steam ([what]; not under Flow or Temp).
 * Change shows the other number, the steam time behind a Stop at.
 */
@Composable
fun ColumnScope.SteamProbeLine(ui: MainUiState, what: Boolean, changing: Boolean, onChange: () -> Unit) {
    val view = ui.probe ?: return
    Row(Modifier.testTag("steam-probe"), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("Milk ${milkTempText(view.milkC, ui.tempUnit)}", style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.SemiBold), color = MaterialTheme.colorScheme.onSurface)
        Text(probeName(view.source), Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        AlphaPill()
    }
    val line = ui.probeLine()?.takeIf { what } ?: return
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(line.text, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, color = if (line.warn) HeatingAmber else MaterialTheme.colorScheme.onSurfaceVariant)
        if (line.change) Text(
            if (changing) "Done" else "Change",
            Modifier.clip(RoundedCornerShape(6.dp)).clickable(role = Role.Button, onClick = onChange).padding(horizontal = 6.dp, vertical = 4.dp),
            style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.SemiBold), color = MaterialTheme.colorScheme.primary,
        )
    }
}
