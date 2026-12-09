package coffee.crema.ui.screens

import coffee.crema.ui.grinderRailDot
import coffee.crema.ui.LiveReadouts
import coffee.crema.settings.Setting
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
 * ScaleScreen — the calm, focused weighing view (/scale), wired to LIVE state.
 *
 * The most important pattern in the app: this screen is CAPABILITY-DRIVEN.
 *   • The Scale-settings panel is HIDDEN until a scale connects, and then
 *     renders only the rows the connected scale actually supports — gated on the
 *     core's `ScaleCapabilities`, never on a concrete scale model.
 *   • Pairing / disconnect are NOT in the header — Connect happens from the
 *     nav-rail Scale pip or the on-screen empty state; Disconnect is inlined as
 *     the last action inside the settings panel.
 *   • Brew-behaviour (auto-tare, stop-on-weight) is NOT a scale capability —
 *     it lives in Settings → Brew defaults. This panel is scale-state only.
 *
 * Live state + actions come from [MainViewModel] (the same funnel the Phase-0
 * readout uses); when the CremaCoreClient / AppState seam lands this swaps to
 * AppState with no layout change.
 */

// ── The screen's view-model of a scale's settings, derived from the core's
// `ScaleCapabilities`. Null / false fields collapse the matching row; a
// weight-only scale maps to an empty settings panel, never a blank card.
data class ScaleCapabilities(
    val name: String,
    val meta: String,
    val flowSmoothing: Boolean = false,
    val antiMistouch: Boolean = false,
    val autoStop: Boolean = false,
    val standby: IntRange? = null, // auto-sleep timeout (minutes)
    val volume: IntRange? = null,  // beeper volume steps
    val canSetUnit: Boolean = false,
    val canBeep: Boolean = false,
)

/** Adapt the core's `ScaleCapabilities` into the screen's row-gating model. */
private fun mapCaps(core: coffee.crema.core.ScaleCapabilities, name: String, meta: String) =
    ScaleCapabilities(
        name = name,
        meta = meta,
        flowSmoothing = core.flow_smoothing,
        antiMistouch = core.anti_mistouch,
        autoStop = core.auto_stop,
        standby = core.standby?.let { it.min.toInt()..it.max.toInt() },
        volume = core.volume?.let { it.min.toInt()..it.max.toInt() },
        // On-scale display-unit (g / oz) control is a later pass — the core
        // models it as set-grams / toggle, not a clean g↔oz segmented yet.
        canSetUnit = false,
        canBeep = core.can_beep,
    )

/** The header meta line, built from the live scale identity. Shared with the
 *  phone scale screen (issue 33) — the established `coffee.crema.ui.screens.X`
 *  cross-shell-helper pattern. */
fun scaleMeta(ui: MainUiState): String =
    buildList {
        add("Connected")
        ui.scaleBatteryPercent?.let { add("$it%") }
        ui.scaleFirmware?.let { add("FW $it") }
    }.joinToString(" · ")

@Composable
fun ScaleScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
) {
    val sp = CremaTheme.spacing
    val ui by vm.ui.collectAsStateWithLifecycle()

    val connected = ui.scaleState == ScaleBleManager.State.READY
    val machineConnected = ui.bleState == De1BleManager.State.READY
    val coreCaps = ui.scaleCapabilities
    val caps: ScaleCapabilities? =
        if (connected && coreCaps != null) {
            mapCaps(coreCaps, name = ui.scaleName ?: "Scale", meta = scaleMeta(ui))
        } else {
            null
        }
    // Dose target = the next cup's dose as the core resolves it (#639, #662):
    // this cup's, else the profile's, else Settings › Brew defaults — the same
    // value Brew shows.
    val target = ui.effectiveBrew().dose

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
        )
        Column(
            Modifier.fillMaxSize().padding(start = sp.edge, top = sp.s4, end = sp.edge, bottom = sp.s5),
            verticalArrangement = Arrangement.spacedBy(sp.s5),
        ) {
            // Devices (#488): Scale | Grinder, pills like Beans' Bags | Roasters.
            Column(verticalArrangement = Arrangement.spacedBy(sp.s3)) {
                Eyebrow("Devices")
                coffee.crema.ui.components.CremaTabSwitch(
                    options = listOf(
                        coffee.crema.ui.components.TabOption("scale", "Scale"),
                        coffee.crema.ui.components.TabOption("grinder", "Grinder", ui.liveGrinders.size),
                    ),
                    value = ui.devicesTab,
                    onChange = vm::openDevicesTab,
                )
            }
            if (ui.devicesTab == "grinder") {
                DevicesGrinderContent(vm, ui, wide = true, modifier = Modifier.weight(1f))
                return@Column
            }
            // Weighing only (brew-modes §3): the guided brew moved to Brew,
            // where picking a recipe opens it (Manual).
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { ScaleHeader(connected, caps) }
                // Both scales remembered: swap which weighs the dose (#665).
                if (ui.showsSwapRoles()) {
                    CremaButton(onClick = vm::swapScaleRoles, variant = CremaButtonVariant.Outlined, icon = "arrows-left-right", label = "Swap roles")
                }
            }
            Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.spacedBy(sp.s5)) {
                // Left column — readout, dose helper, recent activity
                Column(Modifier.weight(1f).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(sp.s4)) {
                    LiveReadouts(vm.live) { live ->
                        val weight = (live.scaleWeightG ?: 0f).toDouble()
                        ScaleHeroRow(
                            connected = connected,
                            weight = weight,
                            weightUnit = ui.weightUnit,
                            onTare = vm::tareScale,
                            onConnect = { onConnect("scale") },
                            onResetPeak = vm::resetScalePeaks,
                            onStartTimer = vm::startScaleTimer,
                        )
                        DoseHelper(connected, weight, target, ui.weightUnit)
                        // The dose scale beside the grinder (#665).
                        coffee.crema.ui.components.DoseScaleCard(
                            ui = ui,
                            liveDoseG = live.doseScaleWeightG,
                            onAdd = { vm.pairScale(coffee.crema.core.ScaleRole.Dose) },
                            onTare = vm::tareDoseScale,
                            onFill = vm::setDoseScaleFillBrew,
                            onDisconnect = vm::disconnectDoseScale,
                            buttonsRows = { DoseScaleButtonsRows(vm, ui, phone = false) },
                        )
                        if (ui.doseScale.askRole) {
                            coffee.crema.ui.components.DoseRoleSheet(
                                ui = ui,
                                liveCupG = live.scaleWeightG,
                                liveDoseG = live.doseScaleWeightG,
                                onConfirm = vm::confirmDoseRole,
                                onNotNow = vm::disconnectDoseScale,
                            )
                        }
                    }
                    RecentActivity(connected, Modifier.weight(1f))
                }
                // Right column — capability-driven settings panel (shared body)
                ScaleSettingsPanel(
                    vm = vm,
                    ui = ui,
                    coreCaps = coreCaps,
                    connected = connected,
                    modifier = Modifier.width(372.dp).fillMaxHeight(),
                )
            }
        }
    }
}

@Composable
private fun ScaleHeader(connected: Boolean, caps: ScaleCapabilities?) {
    Column {
        Eyebrow(if (connected) "Connected scale" else "Scale")
        Text(
            if (connected && caps != null) caps.name else "No scale connected",
            style = MaterialTheme.typography.headlineLarge,
            color = MaterialTheme.colorScheme.onSurface,
        )
        Text(
            if (connected && caps != null) caps.meta else "Pair a scale to weigh your dose and stop shots by weight.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun ScaleHeroRow(
    connected: Boolean,
    weight: Double,
    weightUnit: String,
    onTare: () -> Unit,
    onConnect: () -> Unit,
    onResetPeak: () -> Unit,
    onStartTimer: () -> Unit,
) {
    val sp = CremaTheme.spacing
    // Readout + actions sit side-by-side when the column is wide, but on a narrower
    // tablet (an 8" tablet, or landscape once the 372dp settings panel takes its
    // share) that starves the hero readout until "grams" wraps a letter at a time —
    // so below ~620dp they stack, giving the readout the full width.
    BoxWithConstraints {
        if (maxWidth < 620.dp) {
            // Compact heights in the stacked layout (~8" tablets): the
            // full-size readout + tare block pushed the dose helper clean
            // off a ~600dp-tall window — issue #35, third report.
            Column(verticalArrangement = Arrangement.spacedBy(sp.s4)) {
                ScaleReadoutCard(connected, weight, weightUnit, Modifier.fillMaxWidth().height(132.dp), compact = true)
                ScaleActionColumn(connected, weightUnit, onTare, onConnect, onResetPeak, onStartTimer, stacked = true, modifier = Modifier.fillMaxWidth())
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(sp.s4)) {
                ScaleReadoutCard(connected, weight, weightUnit, Modifier.weight(1f))
                ScaleActionColumn(connected, weightUnit, onTare, onConnect, onResetPeak, onStartTimer, stacked = false, modifier = Modifier.width(280.dp))
            }
        }
    }
}

@Composable
private fun ScaleReadoutCard(
    connected: Boolean,
    weight: Double,
    weightUnit: String,
    modifier: Modifier,
    /** Stacked (~8" tablet) sizing: the phone's 96sp hero instead of the
     *  132sp tablet one, so the digits fit the shorter card (issue #35). */
    compact: Boolean = false,
) {
    val sp = CremaTheme.spacing
    CremaCard(modifier) {
        Box(Modifier.fillMaxWidth().padding(if (compact) sp.s4 else sp.s5), contentAlignment = Alignment.Center) {
            // Number + unit are inline baseline siblings (never absolute) so the
            // unit can't collide with a wide value — the bug the PWA avoids too.
            Row(verticalAlignment = Alignment.Bottom) {
                val hero = convertWeight((if (connected) weight else 0.0).toFloat(), weightUnit)
                Text(
                    hero.value,
                    style = if (compact) CremaTheme.readout.readoutXl else CremaTheme.readout.readoutHero,
                    color = if (connected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.outline,
                    maxLines = 1,
                )
                Text(
                    if (weightUnit == "oz") "oz" else "grams",
                    style = MaterialTheme.typography.bodyLarge.copy(fontSize = 28.sp, lineHeight = 32.sp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    softWrap = false,
                    modifier = Modifier.padding(start = 8.dp, bottom = if (compact) 14.dp else 24.dp),
                )
            }
        }
    }
}

@Composable
private fun ScaleActionColumn(
    connected: Boolean,
    weightUnit: String,
    onTare: () -> Unit,
    onConnect: () -> Unit,
    onResetPeak: () -> Unit,
    onStartTimer: () -> Unit,
    stacked: Boolean,
    modifier: Modifier,
) {
    val sp = CremaTheme.spacing
    Column(modifier, verticalArrangement = Arrangement.spacedBy(sp.s3)) {
        if (connected) {
            Surface(
                onClick = onTare,
                shape = MaterialTheme.shapes.large,
                color = MaterialTheme.colorScheme.primary,
                // Fills the row height when beside the readout; a fixed —
                // compact — block when stacked (~8" tablets, issue #35).
                modifier = (if (stacked) Modifier.height(88.dp) else Modifier.weight(1f)).fillMaxWidth(),
            ) {
                Column(
                    Modifier.padding(horizontal = sp.s5, vertical = if (stacked) 12.dp else 22.dp),
                    verticalArrangement = Arrangement.Center,
                ) {
                    Eyebrow("Tare", color = MaterialTheme.colorScheme.onPrimary.copy(alpha = 0.8f))
                    Row(verticalAlignment = Alignment.Bottom) {
                        val tareZero = convertWeight(0f, weightUnit)
                        Text(
                            tareZero.value,
                            style = if (stacked) CremaTheme.readout.readoutMd else CremaTheme.readout.readoutLg,
                            color = MaterialTheme.colorScheme.onPrimary,
                        )
                        Text(
                            " ${tareZero.unit}",
                            style = MaterialTheme.typography.bodyLarge.copy(fontSize = 20.sp),
                            color = MaterialTheme.colorScheme.onPrimary.copy(alpha = 0.75f),
                            modifier = Modifier.padding(start = 4.dp, bottom = 4.dp),
                        )
                    }
                }
            }
            if (stacked) {
                // Side-by-side halves the vertical the two pills used to take.
                Row(horizontalArrangement = Arrangement.spacedBy(sp.s3)) {
                    ScalePillButton(icon = "arrow-counter-clockwise", label = "Reset peak", onClick = onResetPeak, modifier = Modifier.weight(1f))
                    ScalePillButton(icon = "timer", label = "Start timer", onClick = onStartTimer, modifier = Modifier.weight(1f))
                }
            } else {
                ScalePillButton(icon = "arrow-counter-clockwise", label = "Reset peak", onClick = onResetPeak)
                ScalePillButton(icon = "timer", label = "Start timer", onClick = onStartTimer)
            }
        } else {
            // FIXED spacers — a weighted Spacer makes this Column expand to the
            // incoming max height, which inflates the whole hero Row and shoves
            // the Dose helper + Recent activity cards off screen.
            if (!stacked) Spacer(Modifier.height(40.dp))
            CremaButton(onClick = onConnect, modifier = Modifier.height(52.dp), variant = CremaButtonVariant.Filled, icon = "bluetooth", label = "Connect scale")
            Text(
                "Choose a nearby scale. Acaia, Bookoo, Decent, Felicita and more are supported.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun DoseHelper(connected: Boolean, weight: Double, target: Double, weightUnit: String) {
    val sp = CremaTheme.spacing
    val targetW = formatWeight(target.toFloat(), weightUnit)
    CremaCard(Modifier.fillMaxWidth().alpha(if (connected) 1f else 0.6f)) {
        Column(Modifier.padding(horizontal = 20.dp, vertical = sp.s4), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "Dose helper · target $targetW",
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            val pct = if (connected) (weight / target).coerceIn(0.0, 1.0).toFloat() else 0f
            LinearProgressIndicator(
                progress = { pct },
                modifier = Modifier.fillMaxWidth().height(10.dp),
                color = MaterialTheme.colorScheme.primary,
                trackColor = MaterialTheme.colorScheme.surfaceContainerHighest,
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(
                    if (connected) "Weighing…" else "Connect a scale to weigh your dose",
                    style = MaterialTheme.typography.labelMedium,
                    color = if (connected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Eyebrow("Target $targetW")
            }
        }
    }
}

@Composable
private fun RecentActivity(connected: Boolean, modifier: Modifier = Modifier) {
    val sp = CremaTheme.spacing
    CremaCard(modifier) {
        Column(Modifier.padding(horizontal = 18.dp, vertical = sp.s4)) {
            Eyebrow("Recent activity")
            Spacer(Modifier.height(8.dp))
            // A real per-scale activity log is a later feature; for now this is
            // an honest empty state rather than fabricated rows.
            Text(
                if (connected) "No scale activity yet this session."
                else "No scale activity yet — connect a scale to begin.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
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
 * The capability-gated scale settings rows, shared by both shells (issue 33).
 * Renders only the rows the connected scale supports, each via [CremaSettingsRow]
 * — so the phone gets dense rows under its `LocalSettingsRowDense`, the tablet the
 * roomy default. [showDisplayMode] gates the on-scale display-mode row.
 */
@Composable
fun ScaleCapabilityRows(
    vm: MainViewModel,
    ui: MainUiState,
    caps: coffee.crema.core.ScaleCapabilities,
    showDisplayMode: Boolean = true,
) {
    // The remembered scale and Forget — the scale-side twin of the DE1's
    // (Settings → Machine → Connection). Not capability-gated.
    coffee.crema.ui.components.RememberedDeviceRow("scale", ui.rememberedScaleAddress != null, vm::forgetScale)
    if (caps.flow_smoothing) CremaSettingsRow("Flow smoothing", "Smooths the live mass-flow readout.", gate = ui.gate(Setting.SCALE_FLOW_SMOOTHING)) {
        CremaSwitch(ui.scaleFlowSmoothing, vm::setScaleFlowSmoothing)
    }
    if (caps.anti_mistouch) CremaSettingsRow("Anti-mistouch", "Ignore accidental taps on the scale.", gate = ui.gate(Setting.SCALE_ANTI_MISTOUCH)) {
        CremaSwitch(ui.scaleAntiMistouch, vm::setScaleAntiMistouch)
    }
    // A scale that sets auto-stop per mode (a Bookoo Ultra on firmware 4+:
    // timing and ratio) gets one row per mode; it doesn't echo them. The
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
    if (showDisplayMode && caps.modes.isNotEmpty()) CremaSettingsRow("Display mode", "What the on-scale display reads out.", gate = ui.gate(Setting.SCALE_MODE)) {
        CremaSegmentedButton(
            options = caps.modes.map { SegOption(it.id.toInt().toString(), it.name) },
            value = (ui.scaleActiveMode ?: caps.modes.first().id.toInt()).toString(),
            onChange = { vm.setScaleMode(it.toInt()) },
        )
    }
    caps.standby?.let { standby ->
        CremaSettingsRow("Auto-sleep", "Minutes of inactivity before the scale sleeps.", gate = ui.gate(Setting.SCALE_STANDBY)) {
            CremaStepper(
                value = ui.scaleStandbyMinutes.toDouble(),
                unit = "min",
                onChange = { vm.setScaleStandbyMinutes(it.toInt()) },
                step = 1.0,
                min = standby.min.toDouble(),
                max = standby.max.toDouble(),
                fmt = { fmt("%.0f",  it) },
            )
        }
    }
    caps.volume?.let { vol ->
        CremaSettingsRow("Beeper volume", "Button & target tone loudness.", gate = ui.gate(Setting.SCALE_VOLUME)) {
            CremaSegmentedButton(
                options = (vol.min.toInt()..vol.max.toInt()).map { SegOption(it.toString(), it.toString()) },
                value = ui.scaleVolume.toString(),
                onChange = { vm.setScaleVolume(it.toInt()) },
            )
        }
    }
}

/** Beep + Disconnect actions for the scale settings panel, shared by both shells. */
@Composable
fun ScaleSettingsFooter(vm: MainViewModel, canBeep: Boolean, modifier: Modifier = Modifier) {
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        if (canBeep) CremaButton(onClick = vm::beepScale, variant = CremaButtonVariant.Tonal, icon = "speaker-high", label = "Beep")
        Spacer(Modifier.weight(1f))
        CremaButton(onClick = vm::disconnectScale, variant = CremaButtonVariant.Text, icon = "link-break", danger = true, label = "Disconnect")
    }
}

/**
 * Tablet scale settings card: the shared capability body ([ScaleCapabilityRows] +
 * [ScaleSettingsFooter]) in a [CremaCard], or an empty state when no scale is
 * connected. The phone uses the same shared body in its own surface (issue 33).
 */
@Composable
private fun ScaleSettingsPanel(
    vm: MainViewModel,
    ui: MainUiState,
    coreCaps: coffee.crema.core.ScaleCapabilities?,
    connected: Boolean,
    modifier: Modifier = Modifier,
) {
    val sp = CremaTheme.spacing
    CremaCard(modifier) {
        Column(Modifier.fillMaxSize().padding(vertical = sp.s4)) {
            Eyebrow("Scale settings", Modifier.padding(horizontal = 20.dp))
            if (!connected || coreCaps == null) {
                // Empty state — explains WHY the panel is blank (never a bug).
                Box(Modifier.fillMaxSize().padding(horizontal = 20.dp, vertical = 28.dp), contentAlignment = Alignment.Center) {
                    CremaEmptyState(
                        icon = "gear-six",
                        message = "No settings yet",
                        description = "Connect a scale to adjust its settings — they'll appear here automatically, based on what the scale supports.",
                    )
                }
            } else {
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
                    ScaleCapabilityRows(vm, ui, coreCaps)
                    // What the scale's own buttons do (#672): only when they reach Crema.
                    if (showScaleButtonsSection(coreCaps, ui.scaleModel)) {
                        Eyebrow("Scale buttons", Modifier.padding(start = 20.dp, end = 20.dp, top = sp.s4))
                        ScaleButtonsSection(vm, ui, phone = false)
                    }
                }
                ScaleSettingsFooter(vm, coreCaps.can_beep, Modifier.padding(start = 20.dp, end = 20.dp, top = sp.s3))
            }
        }
    }
}
