package coffee.crema.ui.screens

import coffee.crema.ui.grinderRailDot
import coffee.crema.ui.probe
import coffee.crema.ui.probeRailDot
import coffee.crema.ui.LiveReadouts
import coffee.crema.core.ScaleRole
import coffee.crema.settings.Setting
import coffee.crema.ui.DoseScaleSettings
import coffee.crema.ui.gate
import coffee.crema.ui.fmt
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.liveGrinders
import coffee.crema.ui.activeProfile
import coffee.crema.ui.effectiveBrew
import coffee.crema.ui.convertWeight
import coffee.crema.ui.formatWeight
import coffee.crema.ui.components.*
import coffee.crema.ui.theme.CremaTheme

/*
 * ScaleScreen — Devices on the tablet: the rail, Scale | Grinder | Milk probe tabs. The
 * Scale tab is direction C of scale-page-redesign.md (#988), shared with the
 * phone in [coffee.crema.ui.components.ScaleTabContent]. The capability rows
 * below ([ScaleCapabilityRows]) are the brew scale's "On the scale" settings
 * for both shells.
 */

@Composable
fun ScaleScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
    onScaleAction: (String) -> Unit = onConnect,
) {
    val sp = CremaTheme.spacing
    val ui by vm.ui.collectAsStateWithLifecycle()
    val connected = ui.scaleState == ScaleBleManager.State.READY
    val machineConnected = ui.bleState == De1BleManager.State.READY

    Row(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        CremaNavigationRail(
            active = "scale",
            onNav = onNav,
            machineConnected = machineConnected,
            scaleConnected = connected,
            onConnect = onConnect,
            devicesTab = ui.devicesTab,
            onOpenDevicesTab = vm::openDevicesTab,
            grinderDot = ui.grinderRailDot(),
            probeDot = ui.probeRailDot(),
            doseScaleConnected = ui.doseScale.link == ScaleBleManager.State.READY,
        )
        Column(
            Modifier.fillMaxSize().padding(start = sp.edge, top = sp.s4, end = sp.edge, bottom = sp.s5),
            verticalArrangement = Arrangement.spacedBy(sp.s5),
        ) {
            // Devices (#488): Scale | Grinder | Milk probe, pills like Beans' Bags | Roasters.
            Column(verticalArrangement = Arrangement.spacedBy(sp.s3)) {
                Eyebrow("Devices")
                coffee.crema.ui.components.CremaTabSwitch(
                    options = listOf(
                        coffee.crema.ui.components.TabOption("scale", "Scale"),
                        coffee.crema.ui.components.TabOption("grinder", "Grinder", ui.liveGrinders.size),
                        coffee.crema.ui.components.TabOption("probe", "Milk probe", live = ui.probe != null),
                    ),
                    value = ui.devicesTab,
                    onChange = vm::openDevicesTab,
                )
            }
            if (ui.devicesTab == "grinder") {
                DevicesGrinderContent(vm, ui, wide = true, modifier = Modifier.weight(1f))
                return@Column
            }
            if (ui.devicesTab == "probe") {
                coffee.crema.ui.components.MilkProbeCard(ui, onScaleAction)
                return@Column
            }
            // Direction C (#988): the table of scales, each row the instrument,
            // with a scale's settings in a column beside it.
            coffee.crema.ui.components.ScaleTabContent(
                vm = vm,
                ui = ui,
                wide = true,
                onConnect = onScaleAction,
                modifier = Modifier.fillMaxWidth().weight(1f),
            )
        }
    }
}

/**
 * A short segment label for one of the core's auto-stop conditions (`0` flow
 * stops, `1` cup removed, `2` filter removed); the core's name otherwise.
 */
private fun autoStopLabel(mode: coffee.crema.core.ModeInfo): String = when (mode.id.toInt()) {
    0 -> "Flow"
    1 -> "Cup"
    2 -> "Filter"
    else -> mode.name
}

/**
 * A segment label for one of the core's display modes where four share a
 * phone's width (`0` flow rate, `5` single weight); the core's name otherwise.
 */
private fun shortModeLabel(mode: coffee.crema.core.ModeInfo): String = when (mode.id.toInt()) {
    0 -> "Flow"
    5 -> "Single"
    else -> mode.name
}

/**
 * The capability-gated scale settings rows, shared by both shells (issue 33).
 * Renders only the rows the connected scale supports, each via [CremaSettingsRow]
 * — so the phone gets dense rows under its `LocalSettingsRowDense`, the tablet the
 * roomy default. [showDisplayMode] gates the on-scale display-mode row.
 */
/** Whether [ScaleCapabilityRows] shows any row for [caps], so an empty
 *  "On the scale" heading is never drawn. */
fun hasScaleCapabilityRows(caps: coffee.crema.core.ScaleCapabilities, showDisplayMode: Boolean = true): Boolean =
    caps.flow_smoothing || caps.anti_mistouch || caps.auto_stop_targets.isNotEmpty() || caps.auto_stop ||
        (showDisplayMode && caps.modes.isNotEmpty()) || caps.standby != null || caps.volume != null ||
        caps.can_choose_unit || caps.power_on != null || caps.shot_timer != null || caps.offered_modes != null || caps.update_hint != null

@Composable
fun ScaleCapabilityRows(
    vm: MainViewModel,
    ui: MainUiState,
    caps: coffee.crema.core.ScaleCapabilities,
    showDisplayMode: Boolean = true,
    role: ScaleRole = ScaleRole.Cup,
) {
    // The values of this role's scale. The dose scale's are null until it says
    // them, and the row shows no value; the brew scale's rows start from the
    // usual ones.
    val dose = ui.doseScale.settings.takeIf { role == ScaleRole.Dose }
    val shown = dose ?: DoseScaleSettings(
        volume = ui.scaleVolume,
        standbyMinutes = ui.scaleStandbyMinutes,
        antiMistouch = ui.scaleAntiMistouch,
        activeMode = ui.scaleActiveMode ?: caps.modes.firstOrNull()?.id?.toInt(),
        powerOn = ui.scalePowerOn,
        offeredModes = ui.scaleOfferedModes,
    )
    fun gate(setting: Setting, known: Boolean) = ui.gate(setting).let { it.copy(unknown = it.unknown || !known) }

    // The remembered scale and Forget — the scale-side twin of the DE1's
    // (Settings → Machine → Connection). Not capability-gated.

    if (caps.flow_smoothing) CremaSettingsRow("Flow smoothing", "Smooths the live mass-flow readout.", gate = ui.gate(Setting.SCALE_FLOW_SMOOTHING)) {
        CremaSwitch(ui.scaleFlowSmoothing, vm::setScaleFlowSmoothing)
    }
    if (caps.anti_mistouch) CremaSettingsRow("Anti-mistouch", "Ignore accidental taps on the scale.", gate = gate(Setting.SCALE_ANTI_MISTOUCH, shown.antiMistouch != null)) {
        CremaSwitch(shown.antiMistouch == true, { vm.setScaleAntiMistouch(it, role) })
    }
    // A scale that sets auto-stop per mode (a Bookoo Ultra on firmware 4+:
    // flow rate and ratio) gets one row per mode; before 4.0.5 it doesn't say
    // what they are, so they start with none picked. The
    // conditions offered are the core's `auto_stop_modes` (V4 adds filter
    // removed).
    val autoStopOptions = caps.auto_stop_modes.map { SegOption(it.id.toString(), autoStopLabel(it)) }
    if (caps.auto_stop_targets.isNotEmpty()) for (target in caps.auto_stop_targets) {
        CremaSettingsRow("Auto-stop · ${target.name}", "What ends the scale's automatic ${target.name.lowercase()} mode.", gate = ui.gate(Setting.SCALE_AUTO_STOP)) {
            CremaSegmentedButton(
                options = autoStopOptions,
                value = ui.scaleAutoStopFor[target.id.toInt()]?.toString() ?: "",
                onChange = { vm.setScaleAutoStopFor(target.id.toInt(), it.toInt()) },
            )
        }
    } else if (caps.auto_stop) CremaSettingsRow("Auto-stop", "How the scale's built-in timer ends.", gate = ui.gate(Setting.SCALE_AUTO_STOP)) {
        CremaSegmentedButton(
            options = autoStopOptions,
            value = (ui.scaleAutoStop ?: 0).toString(),
            onChange = { vm.setScaleAutoStop(it.toInt()) },
        )
    }
    // More than three modes (a Bookoo Mini from 1.5.1) don't fit beside the
    // title: the control goes under it, at the row's full width.
    val manyModes = caps.modes.size > 3
    if (showDisplayMode && caps.modes.isNotEmpty()) CremaSettingsRow(
        "Display mode",
        if (manyModes) "What the on-scale display reads out. Single is single weight." else "What the on-scale display reads out.",
        stacked = manyModes,
        gate = gate(Setting.SCALE_MODE, shown.activeMode != null),
    ) {
        CremaSegmentedButton(
            options = caps.modes.map { SegOption(it.id.toInt().toString(), if (manyModes) shortModeLabel(it) else it.name) },
            fillWidth = manyModes,
            value = shown.activeMode?.toString() ?: "",
            onChange = { vm.setScaleMode(it.toInt(), role) },
        )
    }
    // The dose scale is in a mode that may zero the beans, in the core's words.
    caps.mode_warning?.takeIf { dose != null && it.mode.toInt() == dose.activeMode }?.let { CremaSettingsRow("", it.text) }
    caps.offered_modes?.let { offered ->
        // Nothing to flip until the scale has said which are on.
        val on = shown.offeredModes
        CremaSettingsRow(offered.title, offered.sub, stacked = true, gate = gate(Setting.SCALE_MODES_OFFERED, on != null)) {
            Column {
                for (mode in offered.options) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    val id = mode.id.toInt()
                    val checked = on != null && id in on
                    Text(mode.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                    CremaSwitch(
                        checked = checked,
                        onCheckedChange = { vm.setScaleModeOffered(id, it, role) },
                        modifier = Modifier.semantics { contentDescription = "${offered.title}: ${mode.name}" },
                        // The last one stays on.
                        enabled = !(checked && on?.size == 1),
                    )
                }
            }
        }
    }
    caps.standby?.let { standby ->
        CremaSettingsRow("Auto-sleep", "Minutes of inactivity before the scale sleeps.", gate = gate(Setting.SCALE_STANDBY, shown.standbyMinutes != null)) {
            CremaStepper(
                value = (shown.standbyMinutes ?: standby.min.toInt()).toDouble(),
                unit = "min",
                onChange = { vm.setScaleStandbyMinutes(it.toInt(), role) },
                step = 1.0,
                min = standby.min.toDouble(),
                max = standby.max.toDouble(),
                fmt = { fmt("%.0f",  it) },
            )
        }
    }
    caps.volume?.let { vol ->
        CremaSettingsRow("Beeper volume", "Button & target tone loudness.", gate = gate(Setting.SCALE_VOLUME, shown.volume != null)) {
            CremaSegmentedButton(
                options = (vol.min.toInt()..vol.max.toInt()).map { SegOption(it.toString(), it.toString()) },
                value = shown.volume?.toString() ?: "",
                onChange = { vm.setScaleVolume(it.toInt(), role) },
            )
        }
    }
    caps.power_on?.let { powerOn ->
        CremaSettingsRow(powerOn.title, powerOn.sub, stacked = true, gate = ui.gate(Setting.SCALE_POWER_ON)) {
            CremaSegmentedButton(
                options = powerOn.options.map { SegOption(it.id.toString(), it.name) },
                fillWidth = true,
                value = shown.powerOn?.toString() ?: "",
                onChange = { vm.setScalePowerOn(it.toInt(), role) },
            )
        }
    }
    caps.shot_timer?.let { ShotTimerRow(it, ui) { id -> vm.setScaleTimerMode(it.scale, id) } }
    // A scale whose display Crema can put in grams or ounces (the Decent). It
    // is the app's weight unit, so it is only shown here, not set.
    if (caps.can_choose_unit) {
        CremaSettingsRow("Display unit", "What the on-scale display reads in. Change it with Weight in Settings › Display.") { Text(ui.weightUnit) }
    }
    // What a newer firmware adds, in the core's words.
    caps.update_hint?.let { CremaSettingsRow("", it) }
}

/** The mode a shot switches the scale to for its timer (#1513). The first
 *  option's name is too long for a phone's segments, so it is a menu. */
@Composable
private fun ShotTimerRow(info: coffee.crema.core.ShotTimerInfo, ui: MainUiState, onPick: (Int) -> Unit) {
    val options = info.setting.options
    val picked = ui.scaleTimerModes.firstOrNull { it.scale == info.scale }?.mode
    val shown = options.firstOrNull { it.id == picked } ?: options.first()
    CremaSettingsRow(info.setting.title, info.setting.sub, stacked = true, gate = ui.gate(Setting.SCALE_TIMER_MODES)) {
        var open by remember { mutableStateOf(false) }
        Box {
            CremaSettingsSelect(shown.name) { open = true }
            DropdownMenu(open, onDismissRequest = { open = false }) {
                for (option in options) DropdownMenuItem(
                    text = { Text(option.name) },
                    trailingIcon = if (option == shown) ({ PhIcon("check", sizeDp = 16, contentDescription = "Selected") }) else null,
                    onClick = { open = false; onPick(option.id.toInt()) },
                )
            }
        }
    }
}
