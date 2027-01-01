package coffee.crema.ui.screens

import coffee.crema.ui.grinderRailDot
import coffee.crema.ui.probeRailDot
import coffee.crema.ui.liveGrinders
import kotlinx.coroutines.launch
import coffee.crema.visualizer.pullWaitingLine
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.CoreBounds
import coffee.crema.ui.RelayPairingRows
import coffee.crema.ui.maintenanceRunText
import coffee.crema.ui.maintenanceRunAllowed
import coffee.crema.ui.FirmwareCardCopy
import coffee.crema.ui.rememberFirmwareCardCopy
import androidx.compose.ui.text.style.TextOverflow
import coffee.crema.drive.DRIVE_RECONNECT_LINE
import coffee.crema.ui.components.VisualizerAccountRows
import coffee.crema.visualizer.VISUALIZER_RECONNECT_LINE
import coffee.crema.visualizer.entityLabel
import coffee.crema.ui.fmt
import coffee.crema.ui.steamEcoSub
import coffee.crema.ui.relativeAgo
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import kotlinx.coroutines.delay
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.core.MmrRegister
import coffee.crema.core.hasCupWarmer
import coffee.crema.core.heaterVoltageFromRaw
import coffee.crema.core.machineModelName
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.rememberScrollMemoryState
import coffee.crema.ui.QcSteam
import coffee.crema.ui.TANK_FULL_ML_UI
import coffee.crema.ui.WATER_WARN_DEFAULT_ML
import coffee.crema.ui.refillSoon
import coffee.crema.ui.REFILL_POINT_MAX_MM
import coffee.crema.ui.REFILL_POINT_MIN_MM
import coffee.crema.ui.formatTankLevel
import coffee.crema.ui.refillPointMm
import coffee.crema.ui.refillThresholdDepthMm
import coffee.crema.ui.tankDepthMm
import coffee.crema.ui.waterWarnThresholdMl
import coffee.crema.ui.components.DRIVE_RESTORE_HINT
import coffee.crema.ui.components.KEEP_CONNECTED_HINT
import coffee.crema.ui.components.RememberedDeviceRow
import coffee.crema.ui.components.CopyDiagnosticsRow
import coffee.crema.ui.components.ReconnectTimelineList
import coffee.crema.ui.components.ReconnectingNotice
import coffee.crema.ui.components.RetryNowPill
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.CremaSlider
import coffee.crema.ui.components.CremaStatusDot
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.CremaTextField
import coffee.crema.ui.components.CremaNavigationRail
import coffee.crema.ui.components.CremaSegmentedButton
import coffee.crema.ui.components.IdleSleepRow
import coffee.crema.settings.Setting
import coffee.crema.ui.gate
import coffee.crema.ui.resetPreferencesTitle
import coffee.crema.ui.components.DisplayIdleRows
import coffee.crema.ui.components.CremaSwitch
import coffee.crema.ui.components.CremaValueUnit
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.CremaSettingsRow
import coffee.crema.ui.components.FlowCalMachineRows
import coffee.crema.ui.remoteHubLabel
import coffee.crema.ui.components.FlowCalProfileRows
import coffee.crema.ui.components.CremaSettingsSelect
import coffee.crema.ui.components.CremaMonoReadout
import coffee.crema.ui.components.MultiDeviceSection
import coffee.crema.ui.components.HubModeRow
import coffee.crema.ui.components.HubHoldsMachineNotice
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.SegOption
import coffee.crema.ui.components.CremaConfirmDialog
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import coffee.crema.decent.DECENT_HISTORY_URL
import coffee.crema.ui.UploadTargetId
import coffee.crema.ui.components.CatchUpRow
import coffee.crema.ui.components.DecentSignInForm
import coffee.crema.ui.components.DecentUploadRows
import coffee.crema.ui.components.decentAccountSummary
import coffee.crema.ui.waterStartsAfterShot

/*
 * Settings — a port of tablet/settings-screen.jsx: a two-pane shell (248dp
 * section-nav rail + a scrolling content pane, max 880) over 8 sections.
 *
 * Controls are wired to the VM where the state exists today (Machine/Scale
 * connect, the three brew-behaviour toggles, Theme, the debug route). Where the
 * design shows a setting that has no source of truth yet (units, water-chemistry,
 * webhooks, sharing) the row renders faithfully with local/optimistic state —
 * persistence behind a SettingsStore is a deferred follow-up, exactly the
 * "render the structure, wire the source later" policy the PWA uses.
 */

/** Sharing › Home automation (#827): a page of its own under Sharing. */
internal const val HOME_AUTOMATION = "home-automation"

private val SETTINGS_SECTIONS = listOf(
    Triple("machine", "sliders-horizontal", "Machine"),
    Triple("notifications", "bell", "Notifications"),
    Triple("brew", "coffee", "Brew defaults"),
    Triple("water", "drop", "Water & maintenance"),
    Triple("display", "monitor", "Display & units"),
    Triple("sharing", "share-network", "Sharing"),
    Triple("calibration", "gauge", "Calibration"),
    Triple("advanced", "wrench", "Advanced"),
    Triple("about", "info", "About"),
)

@Composable
fun SettingsScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
    /** A section to show once (the remote status chip opens "advanced",
     *  where Multi-device lives); [onSectionOpened] clears the request. */
    openSection: String? = null,
    onSectionOpened: () -> Unit = {},
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val firmwareFlow by vm.firmware.ui.collectAsStateWithLifecycle()
    val flowCalUi by vm.flowCal.ui.collectAsStateWithLifecycle()
    val connected = ui.bleState == De1BleManager.State.READY
    val scaleConnected = ui.scaleState == ScaleBleManager.State.READY
    var active by rememberSaveable { mutableStateOf("machine") }
    LaunchedEffect(openSection) {
        if (openSection != null) {
            active = openSection
            onSectionOpened()
        }
    }
    // Staged destructive-action confirms + SAF export — shared with the phone
    // shell (issue 27). Rows flip confirm.* flags; SettingsConfirmDialogs renders.
    val confirm = rememberSettingsConfirmState(vm)
    SettingsConfirmDialogs(confirm, vm, ui)

    // ── Local design-faithful prefs (persistence deferred to a SettingsStore) ──
    // Pilled placeholder rows keep local state only (their pills mark them
    // not-implemented); everything functional reads ui.* / AppPrefs.
    var density by rememberSaveable { mutableStateOf("comfortable") }
    var waterSource by rememberSaveable { mutableStateOf("filtered") }
    var hardnessPpm by rememberSaveable { mutableStateOf(68) }
    var tdsPpm by rememberSaveable { mutableStateOf(110) }

    Row(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        CremaNavigationRail(
            active = "settings",
            onNav = onNav,
            machineConnected = connected,
            scaleConnected = scaleConnected,
            onConnect = onConnect,
            devicesTab = ui.devicesTab,
            onOpenDevicesTab = vm::openDevicesTab,
            grinderDot = ui.grinderRailDot(),
            probeDot = ui.probeRailDot(),
            doseScaleConnected = ui.doseScale.link == coffee.crema.ble.ScaleBleManager.State.READY,
        )
        Row(Modifier.weight(1f).fillMaxHeight()) {
            // ── Section nav (248dp) ──────────────────────────────────────────
            Column(
                Modifier.width(248.dp).fillMaxHeight().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 20.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Column(Modifier.padding(start = 4.dp, bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Eyebrow("Preferences")
                    Text("Settings", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onSurface)
                }
                SETTINGS_SECTIONS.forEach { (id, icon, label) ->
                    SetNavItem(icon, label, active == id || (id == "sharing" && active == HOME_AUTOMATION)) { active = id }
                }
            }
            Box(Modifier.width(1.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outlineVariant))

            // ── Content pane ─────────────────────────────────────────────────
            Column(
                // One scroll position per section (issue #123): switching
                // sections no longer carries one page's offset into the next,
                // and each comes back where it was.
                Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollMemoryState("settings/pane/$active")).widthIn(max = 880.dp).padding(start = 32.dp, top = 28.dp, end = 32.dp, bottom = 40.dp),
                verticalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                when (active) {
                    "machine" -> {
                        SetHead("Hardware", "Machine", "Your espresso machine, scale, and grinder. Crema talks to these over Bluetooth.")
                        MachineHeroCard(
                            connected = connected,
                            stateLabel = if (connected) "Connected · ${ui.machineState ?: "syncing…"}" else "Not connected",
                            // BUG FIX: this row previously showed a hardcoded
                            // "v1352" (and even fell back to the SCALE firmware) —
                            // it must reflect the MACHINE firmware the DE1 reports.
                            firmware = if (connected) firmwareLabel(ui.de1MachineInfo, ui.de1Firmware).takeIf { it != "—" } else null,
                            model = if (connected) machineModelLabel(ui.de1MachineInfo).takeIf { it != "—" } else null,
                            board = if (connected) cpuBoardLabel(ui.de1MachineInfo).takeIf { it != "—" } else null,
                            ble = if (connected) (ui.de1BluetoothAddress ?: "Paired") else null,
                            onConnect = { onConnect("machine") },
                            firmwareCopy = rememberFirmwareCardCopy(ui.de1MachineInfo[MmrRegister.FirmwareVersion], connected),
                            onUpdateFirmware = if (connected || firmwareFlow.status != null) ({ vm.firmware.open() }) else null,
                            firmwareBusy = firmwareFlow.status != null,
                        )
                        if (!connected && ui.de1Reconnecting) {
                            ReconnectingNotice("DE1", onRetry = { vm.retryReconnectNow(true) })
                        }
                        // Another hub holds the machine: say how to get it here.
                        if (!connected) HubHoldsMachineNotice(ui, onConnectThrough = vm::switchToSecondary)
                        SetGroup("Connection") {
                            // The one reconnect control: the remembered DE1 and
                            // Forget (replaces the Auto-connect switch and the
                            // separate "Reconnect when nearby" row).
                            RememberedDeviceRow("DE1", ui.rememberedDe1Address != null, vm::forgetDe1)
                            // Screen-off keep-alive (#65): a foreground service
                            // that keeps the link + reconnect loop alive with the
                            // screen off — engages only while charging. Turning it
                            // on also sets up Android's "nearby" association once,
                            // so the service can restart from the background.
                            CremaSettingsRow("Keep connected in the background", KEEP_CONNECTED_HINT) {
                                CremaSwitch(ui.keepConnectedScreenOff, vm::setKeepConnectedScreenOff)
                            }
                            // Tablet charging from the DE1's USB port (Decenza BatteryManager modes; default Always on, as decaid):
                            // core decides from the tablet battery on connect and every minute after;
                            // an explicit disconnect always leaves it on.
                            CremaSettingsRow("Tablet charging", "For a tablet powered from the DE1's USB port. Always (the default) never switches the port off; Smart keeps the battery between 55 and 65 %, High between 90 and 95 %.") {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("smart", "Smart"), SegOption("smartHigh", "High"), SegOption("alwaysOn", "Always")),
                                    value = ui.usbChargingMode,
                                    onChange = vm::setUsbChargingMode,
                                )
                            }
                            // Fan threshold is REAL: written now + re-seeded on every
                            // connect (the DE1 forgets it across power cycles, #31).
                            // Commit goes through a confirm dialog — Decenza treats
                            // this as an expert calibration setting behind a warning.
                            CremaSettingsRow("Fan on above", "Internal temperature that turns the case fan on. Higher = quieter idle; 0 = always on.", gate = ui.gate(Setting.FAN_THRESHOLD)) {
                                var pendingFan by remember { mutableStateOf<Float?>(null) }
                                CremaSlider(
                                    value = ui.fanThresholdC,
                                    min = 0f, max = 60f, step = 1f,
                                    fmt = { if (it <= 0f) "Always on" else fmt("%.0f °C", it) },
                                    onCommit = { pendingFan = it },
                                )
                                pendingFan?.let { v ->
                                    CremaConfirmDialog(
                                        title = "Change fan threshold?",
                                        body = if (v <= 0f) {
                                            "The case fan cools the DE1’s electronics. Setting 0 keeps it running whenever the machine is on. The value is written to the machine now and re-applied on every connect."
                                        } else {
                                            "The case fan cools the DE1’s electronics. Above ${fmt("%.0f", v)} °C the fan turns on — a higher threshold runs it less (quieter) but the electronics run warmer. Written to the machine now and re-applied on every connect."
                                        },
                                        confirmLabel = if (v <= 0f) "Set to always on" else "Set to ${fmt("%.0f", v)} °C",
                                        onConfirm = { vm.setFanThreshold(v); pendingFan = null },
                                        onDismiss = { pendingFan = null },
                                    )
                                }
                            }
                            // GHC status is READ-ONLY: whether the firmware gates
                            // shot-start on the group-head touch is machine-owned
                            // (GhcInfo 0x80381C), not app-writable. The old write-toggle
                            // wrote the dead GhcMode 0x803820 and always snapped back
                            // (audit F2/F3, verified vs de1app + reaprime).
                            val (ghcLabel, ghcSub) = ghcStatus(ui)
                            CremaSettingsRow("Group Head Controller (GHC)", ghcSub, last = true, needsConnection = !connected) {
                                CremaMonoReadout(ghcLabel, color = MaterialTheme.colorScheme.onSurface)
                            }
                        }
                        // Machine sleep: the core's idle-sleep timer (de1app "Cool
                        // down after", Decenza autoSleepMinutes) and sleep-on-quit.
                        SetGroup("Machine sleep") {
                            IdleSleepRow(ui.idleSleepMin, vm::setIdleSleepMin, CremaStepperStyle.Bare, ui.gate(Setting.IDLE_SLEEP))
                            coffee.crema.ui.components.MachineScheduleRows(
                                schedule = ui.machineSchedule,
                                isBengle = hasCupWarmerPlate(ui.de1MachineInfo),
                                onChange = vm::setMachineSchedule,
                                gate = ui.gate(Setting.MACHINE_SCHEDULE),
                                hubLabel = ui.remoteHubLabel(),
                            )
                            // Quit ≠ background: the swipe-away signal rides a tiny
                            // service's onTaskRemoved (see QuitSleep) — best-effort,
                            // idle-only, primary-only.
                            CremaSettingsRow("Sleep the DE1 when you quit Crema", "Swiping Crema out of recents puts an idle machine to sleep straight away (best effort). Just switching apps never sleeps it.", last = true) {
                                CremaSwitch(ui.sleepOnQuit, vm::setSleepOnQuit)
                            }
                        }
                        SetGroup("Identity") {
                            CremaSettingsRow("Model") { CremaMonoReadout(machineModelLabel(ui.de1MachineInfo), color = MaterialTheme.colorScheme.onSurface) }
                            // Non-blocking notice when Decent lists this serial as stolen.
                            CremaSettingsRow("Serial number", if (ui.serialStolen) STOLEN_SERIAL_NOTICE else null) { CremaMonoReadout(serialLabel(ui.de1MachineInfo), color = MaterialTheme.colorScheme.onSurface) }
                            CremaSettingsRow("CPU board") { CremaMonoReadout(cpuBoardLabel(ui.de1MachineInfo), color = MaterialTheme.colorScheme.onSurface) }
                            CremaSettingsRow("Firmware") { CremaMonoReadout(firmwareLabel(ui.de1MachineInfo, ui.de1Firmware), color = MaterialTheme.colorScheme.onSurface) }
                            CremaSettingsRow("Heater voltage", last = true) { CremaMonoReadout(heaterVoltageLabel(ui.de1MachineInfo), color = MaterialTheme.colorScheme.onSurface) }
                        }
                        SetGroup("Diagnostics") {
                            CremaSettingsRow("Connection state") { CremaMonoReadout(if (!connected) "Disconnected" else if (ui.machineStateName == null) "Syncing…" else "Ready", color = MaterialTheme.colorScheme.onSurface) }
                            CremaSettingsRow("GATT verified") { CremaStatusDot(connected) }
                            CremaSettingsRow("Machine state") { CremaMonoReadout(ui.machineState ?: "—", color = MaterialTheme.colorScheme.onSurface) }
                            // Readable error copy (core `subStateErrorMessage`, web parity),
                            // shown only while the substate is an error.
                            ui.machineError?.let { err ->
                                CremaSettingsRow("Machine error") { CremaMonoReadout(err, color = MaterialTheme.colorScheme.error) }
                            }
                            CremaSettingsRow("Notifications received", last = true) { CremaMonoReadout(if (connected) "—" else "0", color = MaterialTheme.colorScheme.onSurface) }
                        }
                        SetGroup("Peripherals") {
                            CremaSettingsRow("Scale", if (scaleConnected) (ui.scaleName ?: "Connected") else if (ui.scaleReconnecting) "Reconnecting…" else "Not paired") {
                                if (scaleConnected) CremaStatusDot(true)
                                else if (ui.scaleReconnecting) RetryNowPill(onRetry = { vm.retryReconnectNow(false) })
                                else CremaButton(onClick = { onConnect("scale") }, variant = CremaButtonVariant.Outlined, label = "Pair")
                            }
                            RememberedDeviceRow("scale", ui.rememberedScaleAddress != null, vm::forgetScale)
                            // Grinders are Devices → Grinder's now (#488): their scales,
                            // the active one, the connected one, and what's stamped on shots.
                            CremaSettingsRow("Grinders", "Your grinders and their grind scales are on Devices.", last = true) {
                                CremaButton(onClick = { vm.openDevicesTab("grinder"); onNav("scale") }, variant = CremaButtonVariant.Outlined, label = "Devices → Grinder")
                            }
                        }
                        // Cup warmer — Bengle hardware only (model >= 128, the web's
                        // hasCupWarmer gate); hidden entirely on other machines.
                        if (hasCupWarmerPlate(ui.de1MachineInfo)) {
                            SetGroup("Cup warmer") {
                                val plate = cupWarmerTempValue(ui.de1MachineInfo) ?: 25
                                CremaSettingsRow(
                                    "Plate temperature", "The Bengle warming plate's target.", last = true,
                                    needsConnection = !connected,
                                    dot = true, dotOn = plate > 0,
                                    onDot = { if (connected) vm.setCupWarmerTemp(if (plate > 0) 0 else 55) },
                                    gate = ui.gate(Setting.CUP_WARMER_TEMP),
                                ) {
                                    CremaStepper(
                                        value = plate.toDouble(), unit = "°C", step = 1.0, min = 0.0, max = 80.0,
                                        fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                        onChange = { if (connected) vm.setCupWarmerTemp(it.toInt()) },
                                    )
                                }
                            }
                        }
                    }
                    "brew" -> {
                        SetHead("Defaults", "Brew defaults", "Seed values for a fresh shot. Per-profile recipes override these.")
                        SetGroup("Targets") {
                            // Persisted (AppPrefs) — these seed "New profile" via
                            // brewDefaultsJson, so the dialled numbers are real.
                            val setDefs = { d: Float, r: Float, t: Float, p: Float -> vm.setBrewDefaults(d, r, t, p) }
                            val dD = ui.defaultDoseG; val dR = ui.defaultRatio; val dT = ui.defaultBrewTempC; val dP = ui.defaultPreinfuseS
                            CremaSettingsRow("Default dose", "Starting dose for a fresh shot.") { CremaStepper(value = dD.toDouble(), unit = "g", step = 0.1, min = 5.0, max = 30.0, fmt = { fmt("%.1f", it) }, style = CremaStepperStyle.Bare, onChange = { setDefs(it.toFloat(), dR, dT, dP) }) }
                            CremaSettingsRow("Default ratio", "Target brew ratio (yield ÷ dose).") { CremaStepper(value = dR.toDouble(), unit = null, step = 0.1, min = 1.0, max = 5.0, fmt = { fmt("1:%.1f", it) }, style = CremaStepperStyle.Bare, onChange = { setDefs(dD, it.toFloat(), dT, dP) }) }
                            CremaSettingsRow("Default brew temp", "Starting group temperature.") { CremaStepper(value = dT.toDouble(), unit = "°C", step = 0.5, min = 80.0, max = 100.0, fmt = { fmt("%.1f", it) }, style = CremaStepperStyle.Bare, onChange = { setDefs(dD, dR, it.toFloat(), dP) }) }
                            CremaSettingsRow("Default pre-infusion", "Low-pressure soak before the main shot.", dot = true, dotOn = dP > 0f, onDot = { setDefs(dD, dR, dT, if (dP > 0f) 0f else 8f) }) { CremaStepper(value = dP.toDouble(), unit = "s", step = 1.0, min = 0.0, max = 60.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare, onChange = { setDefs(dD, dR, dT, it.toFloat()) }) }
                            // Default barista (dye2 audit #1): stamped on each new shot and brew.
                            CremaSettingsRow("Barista", "Saved on each new shot and brew; change it per shot in History.", last = true) {
                                CremaTextField(
                                    value = ui.baristaName,
                                    onValueChange = vm::setBaristaName,
                                    placeholder = "Your name",
                                    singleLine = true,
                                    modifier = Modifier.width(240.dp),
                                )
                            }
                        }
                        SetGroup("Shot behaviour") {
                            CremaSettingsRow("Auto-tare on shot start", "Zero the scale automatically when extraction begins.", gate = ui.gate(Setting.AUTO_TARE)) { CremaSwitch(ui.autoTare, vm::setAutoTare) }
                            CremaSettingsRow("Stop on weight", "End the shot once the target yield is reached.", gate = ui.gate(Setting.STOP_ON_WEIGHT)) { CremaSwitch(ui.stopOnWeight, vm::setStopOnWeight) }
                            CremaSettingsRow("Volume stop with scale", "Also stop at the profile's max volume while a scale is connected. Off = volume only applies without a scale.", gate = ui.gate(Setting.VOLUME_STOP_WITH_SCALE)) { CremaSwitch(ui.volumeStopWithScale, vm::setVolumeStopWithScale) }
                            CremaSettingsRow(coffee.crema.ui.CoreCopy.flowEstimateStop.title, coffee.crema.ui.CoreCopy.flowEstimateStop.sub, gate = ui.gate(Setting.FLOW_ESTIMATE_STOP)) { CremaSwitch(ui.flowEstimateStop, vm::setFlowEstimateStop) }
                            coffee.crema.ui.components.RetentionRow(
                                flowCalUi.retention,
                                vm.flowCal::useRetentionDefaults,
                                vm.flowCal::learnRetentionAgain,
                                remoteNote = "Change on ${ui.remoteHubLabel()}",
                            )
                            CremaSettingsRow("Require scale to start", "Refuse to start a shot that has a weight target while no scale is connected — instead of the default warn-and-continue.", gate = ui.gate(Setting.REQUIRE_SCALE)) { CremaSwitch(ui.requireScale, vm::setRequireScale) }
                            // Max shot duration — persisted in AppPrefs + read from
                            // ui.maxShotDurationS so it survives + shows on Brew's stop
                            // conditions. The stepper pushes each change through the VM.
                            CremaSettingsRow(
                                "Max shot duration", "Hard time cap — also a Brew stop condition.",
                                dot = true, dotOn = ui.maxShotDurationS > 0f,
                                onDot = { vm.setMaxShotDuration(if (ui.maxShotDurationS > 0f) 0f else 60f) },
                                gate = ui.gate(Setting.MAX_SHOT_DURATION),
                            ) {
                                val maxDur = ui.maxShotDurationS.toInt()
                                CremaStepper(
                                    value = maxDur.toDouble(), unit = "s", step = CoreBounds.brewDefaults.maxShotDurationS.step.toDouble(),
                    min = CoreBounds.brewDefaults.maxShotDurationS.min.toDouble(), max = CoreBounds.brewDefaults.maxShotDurationS.max.toDouble(),
                                    fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                    onChange = { vm.setMaxShotDuration(it.toFloat()) },
                                )
                            }
                            CremaSettingsRow("Group flush before each shot", "Stabilise the group temperature with a short flush. Runs only on machines that take Crema's start.", last = ui.waterFollow.setting?.shown != true, gate = ui.gate(Setting.PRE_FLUSH)) { CremaSwitch(ui.preFlush, vm::setPreFlush) }
                            WaterAfterShotRow(ui, vm, last = true)
                        }
                        // Steam dials + behaviour in one place (issue 43: the QC
                        // sheet was the only surface for temp / time / flow). The
                        // dials are the SAME persisted QC overrides — editing here
                        // or in Quick Controls stays in sync, writes to the DE1
                        // immediately, and re-seeds on every connect.
                        SetGroup("Steam") {
                            val steamOn = ui.qcSteamTempC > 0f
                            CremaSettingsRow(
                                "Steam temperature", "Steam boiler target. Off disables the steam heater entirely.",
                                dot = true, dotOn = steamOn,
                                onDot = { vm.setQcSteamTemp(if (steamOn) 0f else QcSteam.DEFAULT_TEMP_C.toFloat()) },
                                gate = ui.gate(Setting.QC_STEAM_TEMP),
                            ) {
                                CremaStepper(
                                    value = (if (steamOn) ui.qcSteamTempC.toDouble() else QcSteam.DEFAULT_TEMP_C),
                                    unit = "°C", step = 1.0, min = QcSteam.MIN_TEMP_C, max = QcSteam.MAX_TEMP_C,
                                    fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                    onChange = { vm.setQcSteamTemp(it.toFloat()) },
                                )
                            }
                            CremaSettingsRow("Steam time", "How long the wand runs before stopping on its own.", gate = ui.gate(Setting.QC_STEAM_TIME)) {
                                CremaStepper(
                                    value = ui.qcSteamTimeS.toDouble(), unit = "s", step = 1.0,
                                    min = QcSteam.MIN_TIME_S, max = QcSteam.MAX_TIME_S,
                                    fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                    onChange = { vm.setQcSteamTime(it.toFloat()) },
                                )
                            }
                            CremaSettingsRow("Steam flow", "Wand flow rate — lower for slower, gentler texturing.", gate = ui.gate(Setting.QC_STEAM_FLOW)) {
                                CremaStepper(
                                    value = ui.qcSteamFlowMlS.toDouble(), unit = "ml/s", step = 0.1,
                                    min = QcSteam.MIN_FLOW_ML_S, max = QcSteam.MAX_FLOW_ML_S,
                                    fmt = { fmt("%.1f", it) }, style = CremaStepperStyle.Bare,
                                    onChange = { vm.setQcSteamFlow(it.toFloat()) },
                                )
                            }
                            CremaSettingsRow("Group flush after steam", "Rinse the group head after steaming — keeps the brew path fresh if you steam before the shot. Runs only on machines that take Crema's start. The wand's own quick purge is the machine's — see two-tap steam stop.", gate = ui.gate(Setting.STEAM_PURGE)) { CremaSwitch(ui.steamPurge, vm::setSteamPurge) }
                            CremaSettingsRow("Two-tap steam stop", "First stop tap ends steaming without the wand's auto-purge; tap again to purge. Written to the machine.", gate = ui.gate(Setting.STEAM_TWO_TAP)) { CremaSwitch(ui.steamTwoTap, vm::setSteamTwoTap) }
                            CremaSettingsRow("Steam eco", steamEcoSub(ui.tempUnit), last = true, gate = ui.gate(Setting.STEAM_ECO)) { CremaSwitch(ui.steamEco, vm::setSteamEco) }
                        }
                        SetGroup("Steam from milk weight") { SteamFromMilkSettings(ui, vm, wide = true) }
                    }
                    "water" -> {
                        SetHead("Upkeep", "Water & maintenance", "Crema tracks water volume and shot counts to remind you when upkeep is due.")
                        // Live tank level (Event.WaterLevel → live.waterLevelMm) — a low
                        // note appears below the threshold. The Reminders group below
                        // is now driven by the real persisted MaintenanceState (the
                        // shell integrates group flow over telemetry into a litre
                        // counter, then derives the readouts via the pure core FFI).
                        SetGroup("Tank") {
                            LiveReadouts(vm.live) { live ->
                                val mm = live.waterLevelMm
                                val low = ui.refillSoon(live)
                                // Rendered through formatTankLevel like every other
                                // tank readout, so this row honours Display & units →
                                // "Water tank". It used to hardcode raw sensor mm,
                                // which is why Settings showed "17 mm" while the Brew
                                // footer showed "49 %" for the same tank
                                // (geota/crema#47). The depth (the event level —
                                // core already added the 5 mm sensor offset) rides
                                // the detail line: it's the number de1app and
                                // Decenza show. The machine's refill threshold is
                                // raw sensor mm (the unit the dial below uses), so
                                // it is converted to depth before it's shown next
                                // to the level.
                                val tank = formatTankLevel(mm, ui.waterLevelUnit, ui.volumeUnit)
                                val depth = live.tankDepthMm()
                                CremaSettingsRow(
                                    "Water tank",
                                    when {
                                        mm == null -> "Connect the DE1 to read the tank level."
                                        low -> "Low — refill soon. ${depth?.toInt()} mm deep, machine refills below ${ui.refillThresholdDepthMm()?.toInt()} mm."
                                        else -> "Tank level looks good — ${depth?.toInt()} mm deep."
                                    },
                                ) {
                                    CremaMonoReadout(
                                        if (mm != null) "${tank.value} ${tank.unit}" else "—",
                                        color = if (low) Color(0xFFDBA764) else MaterialTheme.colorScheme.onSurface,
                                    )
                                }
                            }
                            // The machine's OWN threshold, written to the DE1 —
                            // not an app-side warning. Below it the DE1 blinks
                            // for water and refuses to pour, so a stale high
                            // value is what makes the machine demand a refill
                            // on a half-full tank. Raw sensor mm (de1app's
                            // "Refill at:" slider units), pushed on change.
                            CremaSettingsRow(
                                "Refill at",
                                "The level where the DE1 itself asks for water. Written to the machine; 5 mm matches de1app and Decenza.",
                                gate = ui.gate(Setting.WATER_REFILL_POINT),
                            ) {
                                CremaStepper(
                                    value = ui.refillPointMm().toDouble(), unit = "mm", step = 1.0,
                                    min = REFILL_POINT_MIN_MM.toDouble(), max = REFILL_POINT_MAX_MM.toDouble(),
                                    fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                    onChange = { vm.setWaterRefillPointMm(it.toFloat()) },
                                )
                            }
                            // Low-water warning (#33 follow-up): once-per-dip
                            // snackbar below this level. Dialled in the user's
                            // tank unit (percent or ml); stored canonical ml.
                            val warnMl = ui.waterWarnThresholdMl()
                            val warnOn = warnMl > 0f
                            val warnDial = if (warnOn) warnMl else WATER_WARN_DEFAULT_ML
                            CremaSettingsRow(
                                "Low-water warning", "Warns once when the tank drops below this level.",
                                last = true, dot = true, dotOn = warnOn,
                                onDot = { vm.setWaterWarnMl(if (warnOn) 0f else WATER_WARN_DEFAULT_ML) },
                            ) {
                                if (ui.waterLevelUnit == "percent") {
                                    CremaStepper(
                                        value = (warnDial / TANK_FULL_ML_UI * 100).toDouble(), unit = "%",
                                        step = 1.0, min = 1.0, max = 50.0,
                                        fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                        onChange = { vm.setWaterWarnMl((it / 100.0 * TANK_FULL_ML_UI).toFloat()) },
                                    )
                                } else {
                                    CremaStepper(
                                        value = warnDial.toDouble(), unit = "ml",
                                        step = 25.0, min = 25.0, max = 550.0,
                                        fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                        onChange = { vm.setWaterWarnMl(it.toFloat()) },
                                    )
                                }
                            }
                        }
                        SetGroup("Cycles") {
                            // "Run now" stages a confirm dialog before driving the DE1's
                            // cycles (web parity: a cycle takes minutes and needs the kit
                            // fitted). Gated on connected AND the core's rule (Idle or
                            // Sleep, which request_machine_state also enforces).
                            val machineIdle = ui.maintenanceRunAllowed()
                            val cycleReady = connected && machineIdle
                            val cycleSub = if (connected && !machineIdle) " Machine must be idle or asleep." else ""
                            // A cycle core is following (held for preheat on old firmware,
                            // starting, or running with the descale countdown) — with Cancel.
                            ui.maintenanceRun?.let { run ->
                                val (runTitle, runSub) = maintenanceRunText(run)
                                CremaSettingsRow(runTitle, runSub) {
                                    CremaButton(onClick = { vm.cancelMaintenance() }, variant = CremaButtonVariant.Outlined, icon = "x", label = "Cancel")
                                }
                            }
                            CremaSettingsRow("Descale", "Run the DE1's descale cycle.$cycleSub", needsConnection = !connected) {
                                CremaButton(onClick = { confirm.pendingCycle = "descale" }, variant = CremaButtonVariant.Outlined, enabled = cycleReady, icon = "play", label = "Run now")
                            }
                            CremaSettingsRow("Group clean", "Run the DE1's cleaning cycle.$cycleSub", needsConnection = !connected) {
                                CremaButton(onClick = { confirm.pendingCycle = "clean" }, variant = CremaButtonVariant.Outlined, enabled = cycleReady, icon = "play", label = "Run now")
                            }
                            CremaSettingsRow("Steam rinse", "Flush the steam wand.$cycleSub", last = true, needsConnection = !connected) {
                                CremaButton(onClick = { confirm.pendingCycle = "steam-rinse" }, variant = CremaButtonVariant.Outlined, enabled = cycleReady, icon = "play", label = "Run now")
                            }
                        }
                        SetGroup("Reminders") {
                            // Real maintenance readouts, driven by ui.maintenanceReadout:
                            // the DE1 has no cumulative water counter, so the shell
                            // integrates group flow over telemetry into a persisted
                            // MaintenanceState and derives these via the pure core FFI.
                            // Each row's "Mark done" rebaselines the matching counter
                            // (filter/descale) or resets its hour clock (clean). An amber
                            // treatment appears when a counter is past its interval.
                            val ro = ui.maintenanceReadout
                            val m = ui.maintenance
                            val filter = ro?.filterRow(m)
                            MaintenanceRow(
                                icon = "funnel",
                                title = "Water filter",
                                note = filter?.note ?: "Awaiting data.",
                                value = filter?.value ?: "—",
                                unit = filter?.unit,
                                pct = filter?.pct ?: 0f,
                                due = filter?.due ?: false,
                                onMarkDone = { vm.markFilterCleaned() },
                            )
                            val descale = ro?.descaleRow(m)
                            MaintenanceRow(
                                icon = "drop",
                                title = "Descale",
                                note = descale?.note ?: "Awaiting data.",
                                value = descale?.value ?: "—",
                                unit = descale?.unit,
                                pct = descale?.pct ?: 0f,
                                due = descale?.due ?: false,
                                onMarkDone = { vm.markDescaled() },
                            )
                            val clean = ro?.cleanRow(m)
                            MaintenanceRow(
                                icon = "wind",
                                title = "Group clean",
                                note = clean?.note ?: "Awaiting data.",
                                value = clean?.value ?: "—",
                                unit = clean?.unit,
                                pct = clean?.pct ?: 0f,
                                due = clean?.due ?: false,
                                onMarkDone = { vm.markCleaned() },
                            )
                            val screen = ro?.screenRow()
                            val burrs = ro.burrRows(ui.liveGrinders)
                            MaintenanceRow(
                                icon = "drop",
                                title = "Shower screen & gasket",
                                note = screen?.note ?: "Awaiting data.",
                                value = screen?.value ?: "—",
                                unit = screen?.unit,
                                pct = screen?.pct ?: 0f,
                                due = screen?.due ?: false,
                                onMarkDone = { vm.markScreenCleaned() },
                                last = burrs.isEmpty(),
                            )
                            burrs.forEachIndexed { i, b ->
                                MaintenanceRow(
                                    icon = "coffee-bean",
                                    title = "Burrs · ${b.name}",
                                    note = b.row.note,
                                    value = b.row.value,
                                    unit = b.row.unit,
                                    pct = b.row.pct,
                                    due = b.row.due,
                                    onMarkDone = { vm.markBurrsReplaced(b.grinderId) },
                                    last = i == burrs.lastIndex,
                                )
                            }
                        }
                        // Maintenance intervals — REAL (persisted MaintenanceState;
                        // the Reminders readouts above recompute immediately). Web
                        // WaterSection's "Maintenance intervals" group, same ranges.
                        SetGroup("Maintenance intervals") {
                            val m2 = ui.maintenance
                            // Each reminder: an arming switch + its interval.
                            // Off = never due (the core readout forces the ok,
                            // so the Brew banner stays silent); the stepper
                            // dims but keeps its value for re-enabling.
                            CremaSettingsRow("Filter capacity", "Litres before a filter change is due.") {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                    CremaSwitch(checked = m2.filterEnabled ?: true, onCheckedChange = { vm.setFilterReminderEnabled(it) })
                                    CremaStepper(
                                        value = m2.filterCapacityLitres, unit = "L", step = 5.0, min = 5.0, max = 500.0,
                                        fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                        enabled = m2.filterEnabled ?: true,
                                        onChange = { vm.setFilterCapacity(it) },
                                    )
                                }
                            }
                            CremaSettingsRow("Descale interval", "Litres of brew water between descales.") {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                    CremaSwitch(checked = m2.descaleEnabled ?: true, onCheckedChange = { vm.setDescaleReminderEnabled(it) })
                                    CremaStepper(
                                        value = m2.descaleIntervalLitres, unit = "L", step = 10.0, min = 10.0, max = 1000.0,
                                        fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                        enabled = m2.descaleEnabled ?: true,
                                        onChange = { vm.setDescaleInterval(it) },
                                    )
                                }
                            }
                            CremaSettingsRow("Clean cycle interval", "Hours of machine-on time between cleans.") {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                    CremaSwitch(checked = m2.cleanEnabled ?: true, onCheckedChange = { vm.setCleanReminderEnabled(it) })
                                    CremaStepper(
                                        value = m2.cleanIntervalHours, unit = "h", step = 1.0, min = 1.0, max = 500.0,
                                        fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                        enabled = m2.cleanEnabled ?: true,
                                        onChange = { vm.setCleanInterval(it) },
                                    )
                                }
                            }
                            val ro2 = ui.maintenanceReadout
                            val burrs2 = ro2.burrRows(ui.liveGrinders)
                            if (ro2 != null) {
                                val shots = ro2.screenIntervalShots.toInt()
                                val days = ro2.screenIntervalDays.toInt()
                                CremaSettingsRow("Shower screen interval", "Clean the shower screen and gasket after this many shots or days, whichever comes first.", last = burrs2.isEmpty()) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                        CremaSwitch(checked = ro2.screenEnabled, onCheckedChange = { vm.setScreenReminderEnabled(it) })
                                        CremaStepper(
                                            value = shots.toDouble(), unit = "shots", step = 10.0, min = 5.0, max = 2000.0,
                                            fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                            enabled = ro2.screenEnabled,
                                            onChange = { vm.setScreenInterval(it.toInt(), days) },
                                        )
                                        CremaStepper(
                                            value = days.toDouble(), unit = "days", step = 1.0, min = 1.0, max = 365.0,
                                            fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                            enabled = ro2.screenEnabled,
                                            onChange = { vm.setScreenInterval(shots, it.toInt()) },
                                        )
                                    }
                                }
                            }
                            burrs2.forEachIndexed { i, b ->
                                CremaSettingsRow("Burr life · ${b.name}", "Kilograms of coffee before new burrs are due. Steel burrs often last around 450 kg.", last = i == burrs2.lastIndex) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                                        CremaSwitch(checked = b.enabled, onCheckedChange = { vm.setBurrReminderEnabled(b.grinderId, it) })
                                        CremaStepper(
                                            value = b.intervalKg, unit = "kg", step = 10.0, min = 10.0, max = 5000.0,
                                            fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare,
                                            enabled = b.enabled,
                                            onChange = { vm.setBurrInterval(b.grinderId, it) },
                                        )
                                    }
                                }
                            }
                        }
                        SetGroup("Water chemistry") {
                            // No core method for water hardness / TDS yet — the controls
                            // mirror the web's (segment + steppers), pilled until real.
                            CremaSettingsRow("Water source", "Your feed water — tunes descale intervals.", soon = "WATER_SOURCE") {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("tap", "Tap"), SegOption("filtered", "Filtered"), SegOption("bottled", "Bottled"), SegOption("rpavlis", "RPavlis")),
                                    value = waterSource,
                                    onChange = { waterSource = it },
                                    uniform = true,
                                )
                            }
                            CremaSettingsRow("Hardness", "General hardness (GH).", soon = "WATER_HARDNESS") {
                                CremaStepper(value = hardnessPpm.toDouble(), unit = "ppm", step = 1.0, min = 0.0, max = 500.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare, onChange = { hardnessPpm = it.toInt() })
                            }
                            CremaSettingsRow("Total dissolved solids", "Measured TDS of your water.", last = true, soon = "WATER_TDS") {
                                CremaStepper(value = tdsPpm.toDouble(), unit = "ppm", step = 1.0, min = 0.0, max = 1000.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.Bare, onChange = { tdsPpm = it.toInt() })
                            }
                        }
                    }
                    "notifications" -> {
                        SetHead("Alerts", "Notifications", "What Crema tells you when it isn't on screen.")
                        coffee.crema.ui.components.NotificationSettingsRows(vm, ui.notifications) { title, content -> SetGroup(title) { content() } }
                    }
                    "display" -> {
                        SetHead("Appearance", "Display & units", "How Crema looks and the units it shows across every readout.")
                        SetGroup("Appearance") {
                            CremaSettingsRow("Theme", "Crema defaults to dark — the machine app is dark-skinned.") {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("light", "Light"), SegOption("dark", "Dark")),
                                    value = if (ui.themeMode == "light") "light" else "dark",
                                    onChange = vm::setThemeMode,
                                    uniform = true,
                                )
                            }
                            CremaSettingsRow("Density", "Card padding and control sizing.", soon = "DENSITY") {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("compact", "Compact"), SegOption("comfortable", "Comfortable"), SegOption("spacious", "Spacious")),
                                    value = density,
                                    onChange = { density = it },
                                    uniform = true,
                                )
                            }
                            coffee.crema.ui.components.GraphBehindRow(ui.graphBehind, vm::setGraphBehind)
                        }
                        SetGroup("Screensaver") {
                            DisplayIdleRows(ui.screensaverAfterMin, vm::setScreensaverAfterMin, ui.keepScreenAwake, vm::setKeepScreenAwake, CremaStepperStyle.Bare)
                            coffee.crema.ui.components.SaverSettingsRows(vm.saver, CremaStepperStyle.Bare)
                            CremaSettingsRow(coffee.crema.ui.CoreCopy.wakeMachineWithSaver.title, coffee.crema.ui.CoreCopy.wakeMachineWithSaver.sub) { CremaSwitch(ui.wakeMachineWithSaver, vm::setWakeMachineWithSaver) }
                            CremaSettingsRow("Keep screen on during brewing", "Holds the display awake while a shot, steam, hot water or a flush runs.", last = true) { CremaSwitch(ui.keepScreenOnBrew, vm::setKeepScreenOnBrew) }
                        }
                        SetGroup("Guided brew cues") {
                            CremaSettingsRow("Cue sound", "A short tone at step changes and before a pour target. Off by default — the step card always flashes.") {
                                CremaSwitch(coffee.crema.ui.brewlog.BrewCueDefaults.soundOn(ui.brewCueSound), vm::setBrewCueSound)
                            }
                            CremaSettingsRow("Cue vibration", "A buzz at the same moments, where the device can vibrate.", last = true) {
                                CremaSwitch(coffee.crema.ui.brewlog.BrewCueDefaults.hapticsOn(ui.brewCueHaptics), vm::setBrewCueHaptics)
                            }
                        }
                        SetGroup("Units") {
                            CremaSettingsRow("Temperature", "Units for every temperature readout.") {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("C", "°C"), SegOption("F", "°F")),
                                    value = ui.tempUnit,
                                    onChange = vm::setTempUnit,
                                    groupWidth = 172.dp,
                                )
                            }
                            CremaSettingsRow("Weight", "Units for dose and yield.") {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("g", "g"), SegOption("oz", "oz")),
                                    value = ui.weightUnit,
                                    onChange = vm::setWeightUnit,
                                    groupWidth = 172.dp,
                                )
                            }
                            CremaSettingsRow("Pressure", "Units for the pressure channel.") {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("bar", "bar"), SegOption("psi", "psi")),
                                    value = ui.pressureUnit,
                                    onChange = vm::setPressureUnit,
                                    groupWidth = 172.dp,
                                )
                            }
                            CremaSettingsRow("Volume", "Units for water and yield volume.") {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("ml", "ml"), SegOption("floz", "fl oz")),
                                    value = ui.volumeUnit,
                                    onChange = vm::setVolumeUnit,
                                    groupWidth = 172.dp,
                                )
                            }
                            CremaSettingsRow("Water tank", "How the Brew screen's tank readout reads.", last = true) {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("ml", "ml"), SegOption("percent", "%")),
                                    value = ui.waterLevelUnit,
                                    onChange = vm::setWaterLevelUnit,
                                    groupWidth = 172.dp,
                                )
                            }
                        }
                    }
                    "sharing" -> {
                        SetHead("Third-party", "Sharing", "Crema is local-only — there's no Crema account. Shots and profiles live on this device. Connect Visualizer if you want to back up, share, or compare shots online.")
                        val vz = ui.visualizer
                        val context = androidx.compose.ui.platform.LocalContext.current
                        // Re-validate the cached account whenever the section opens.
                        LaunchedEffect(Unit) { vm.visualizer.refreshAccount() }
                        val openUrl: (String) -> Unit = { url ->
                            context.startActivity(
                                android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(url)),
                            )
                        }
                        VisualizerHeroCard(
                            vz = vz,
                            onSignIn = { vm.visualizer.beginSignIn(openUrl) },
                            onSignOut = { vm.visualizer.signOut() },
                            onForget = { vm.visualizer.signOut(quiet = true) },
                            onTest = { vm.visualizer.testConnection() },
                            onOpenSite = { openUrl("https://visualizer.coffee") },
                        )
                        // Connected-state sync controls (web shows BeanSyncSection here;
                        // Android v1 = the shots-push controls).
                        if (vz.signedIn) {
                            SetGroup("Sync") {
                                val noTelemetry = ui.sharing.noTelemetryShots
                                val unsyncedCount = ui.history.noVisualizerId - noTelemetry
                                val lastSyncLabel = vz.lastShotSyncAt?.let {
                                    coffee.crema.ui.relativeAgo(it)
                                } ?: "never"
                                coffee.crema.ui.components.BeanSyncDirectionRows(
                                    beanCount = ui.beans.size,
                                    roasterCount = ui.roasters.size,
                                    lastSyncLabel = vz.beanLastSyncAt?.let { coffee.crema.ui.relativeAgo(it) } ?: "never",
                                    beansDirection = vz.beansDirection,
                                    roastersDirection = vz.roastersDirection,
                                    premium = vz.premium,
                                    onBeansDirection = vm.visualizer::setBeansDirection,
                                    onRoastersDirection = vm.visualizer::setRoastersDirection,
                                    stacked = false,
                                )
                                CremaSettingsRow(
                                    "Shots",
                                    "${ui.history.size} shot(s)" +
                                        (if (unsyncedCount > 0) " · $unsyncedCount unsynced" else "") +
                                        (if (noTelemetry > 0) " · $noTelemetry without telemetry" else "") +
                                        ". Last sync: $lastSyncLabel. Free.",
                                ) {
                                    CremaSegmentedButton(
                                        options = listOf(
                                            SegOption("off", "Off"),
                                            SegOption("backup", "Backup"),
                                            SegOption("pull", "Pull"),
                                            SegOption("two-way", "Two-way"),
                                        ),
                                        value = vz.shotsDirection,
                                        onChange = vm.visualizer::setShotsDirection,
                                        uniform = true,
                                    )
                                }
                                CremaSettingsRow("Upload finished shots", "Push each shot to Visualizer as it finishes (needs a pushing direction).") {
                                    CremaSwitch(vz.autoUpload, vm::setVisualizerAutoUpload, enabled = vz.shotsDirection == "backup" || vz.shotsDirection == "two-way")
                                }
                                VisualizerAccountRows(vz, ui.sharing.visualizerUnsent, vm.visualizer::answerAccountChange)
                                ui.sharing.catchUpOffer?.takeIf { it.destination == UploadTargetId.Visualizer }?.let { offer ->
                                    CatchUpRow(offer, busy = ui.sharing.catchUpBusy, onUpload = vm::runCatchUp, onDismiss = vm::dismissCatchUp)
                                }
                                CremaSettingsRow(
                                    "Sync now",
                                    vz.pullWaitingUntil?.let(::pullWaitingLine)
                                        ?: ("One full sync across every enabled entity — beans and roasters, then shots." +
                                            (if (unsyncedCount == 0) " All ${ui.history.size} local shots are on Visualizer."
                                            else " $unsyncedCount local shot(s) not uploaded yet.")),
                                ) {
                                    CremaButton(
                                        onClick = { vm.visualizer.syncNow() },
                                        variant = CremaButtonVariant.Outlined,
                                        icon = "arrows-clockwise",
                                        enabled = (vz.shotsDirection != "off" || vz.beansDirection != "off" || vz.roastersDirection != "off") && !vz.busy && !vz.syncing,
                                        label = if (vz.syncing) "Syncing…" else "Sync now",
                                    )
                                }
                                CremaSettingsRow("Re-sync shots", "Re-pull everything from Visualizer, de-duplicated.", last = vz.premium != false) {
                                    CremaButton(
                                        onClick = { confirm.pendingResync = true },
                                        variant = CremaButtonVariant.Outlined,
                                        icon = "clock-counter-clockwise",
                                        enabled = !vz.busy && !vz.syncing,
                                        label = "Re-sync all",
                                    )
                                }
                                if (vz.premium == false) {
                                    coffee.crema.ui.components.PremiumPushNotice(onUpgrade = { openUrl("https://visualizer.coffee/premium") })
                                }
                            }
                            // Upload options — defaults applied to every upload (web's
                            // separate group; per-shot privacy overrides live in History).
                            SetGroup("Upload options") {
                                CremaSettingsRow("Default privacy", "Public = community feed; unlisted = direct link only; private = just you. Shots can override this in History.") {
                                    CremaSegmentedButton(
                                        options = listOf(SegOption("public", "Public"), SegOption("unlisted", "Unlisted"), SegOption("private", "Private")),
                                        value = vz.privacy,
                                        onChange = vm.visualizer::setPrivacy,
                                        uniform = true,
                                    )
                                }
                                CremaSettingsRow("Include profile", "Attach the full recipe (every segment) to uploads.") { CremaSwitch(vz.includeProfile, vm.visualizer::setIncludeProfile) }
                                CremaSettingsRow("Include tasting notes", "Attach your journal text to uploads. Ratings always ride along.", last = true) { CremaSwitch(vz.includeNotes, vm.visualizer::setIncludeNotes) }
                            }
                        }
                        if (vz.signedIn || ui.decent.linked || ui.sharing.syncLog.isNotEmpty()) {
                            var showLog by remember { mutableStateOf(false) }
                            SetGroup("Recent activity") {
                                CremaSettingsRow(
                                    "Sync log",
                                    if (ui.sharing.syncLog.isEmpty()) "No sync activity yet."
                                    else "${ui.sharing.syncLog.size} recent event(s).",
                                    last = !showLog || ui.sharing.syncLog.isEmpty(),
                                ) {
                                    CremaButton(
                                        onClick = { showLog = !showLog },
                                        variant = CremaButtonVariant.Text,
                                        label = if (showLog) "Hide log" else "Show log",
                                        enabled = ui.sharing.syncLog.isNotEmpty(),
                                    )
                                }
                                if (showLog) {
                                    ui.sharing.syncLog.forEachIndexed { i, entry ->
                                        SyncLogRow(entry, last = i == ui.sharing.syncLog.lastIndex)
                                    }
                                }
                            }
                        }
                        // Decent account (#84) — the owner's shot history on decentespresso.com.
                        val dc = ui.decent
                        DecentAccountCard(
                            dc = dc,
                            connectedSerial = ui.sharing.connectedSerial,
                            serialOnAccount = ui.sharing.connectedSerialOnDecent,
                            onSignIn = { e, p -> vm.decent.signIn(e, p) },
                            onSignOut = { vm.decent.signOut() },
                            onOpenSite = { openUrl(DECENT_HISTORY_URL) },
                        )
                        if (dc.linked) {
                            SetGroup("Decent shot history") {
                                DecentUploadRows(
                                    dc = dc,
                                    offer = ui.sharing.catchUpOffer,
                                    busy = ui.sharing.catchUpBusy,
                                    onAutoUpload = vm::setDecentAutoUpload,
                                    onRunCatchUp = vm::runCatchUp,
                                    onDismissCatchUp = vm::dismissCatchUp,
                                )
                            }
                        }
                        SetGroup("Backup & restore") {
                            CremaSettingsRow("Back up everything", "All custom profiles, beans, roasters, shots, settings and bag photos in one .crema.zip.") {
                                BackUpEverythingButton(vm, confirm.launchSaveFile)
                            }
                            CremaSettingsRow("Restore — merge", coffee.crema.ui.MERGE_RULE) {
                                CremaButton(onClick = { confirm.launchRestore(MainViewModel.RestoreMode.MERGE) }, variant = CremaButtonVariant.Outlined, icon = "upload-simple", label = "Merge")
                            }
                            CremaSettingsRow("Restore — replace", "Wipe this device, then restore fully from a backup. Can't be undone.") {
                                CremaButton(onClick = { confirm.launchRestore(MainViewModel.RestoreMode.WIPE) }, variant = CremaButtonVariant.Outlined, icon = "trash", label = "Replace")
                            }
                            De1appImportRow(ui, confirm.launchDe1appImport)
                        }
                        val ds = ui.drive
                        SetGroup("Google Drive") {
                            if (ds.playAgain) {
                                CremaSettingsRow("Use Google Play services again", coffee.crema.drive.DRIVE_PLAY_AGAIN_HINT) {
                                    CremaButton(onClick = { vm.drive.usePlayServicesAgain() }, variant = CremaButtonVariant.Outlined, enabled = !ds.busy, label = "Use again")
                                }
                            }
                            if (!ds.connected) {
                                if (ds.needsReconnect) {
                                    CremaSettingsRow("Reconnect Google Drive", DRIVE_RECONNECT_LINE, last = !ds.browserInstead) {
                                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                                            CremaButton(onClick = { vm.drive.disconnect(quiet = true) }, variant = CremaButtonVariant.Text, enabled = !ds.busy, label = "Forget")
                                            CremaButton(onClick = { vm.drive.beginSignIn(openUrl) }, variant = CremaButtonVariant.Filled, icon = "cloud", enabled = ds.configured && !ds.busy, label = "Reconnect")
                                        }
                                    }
                                } else {
                                    CremaSettingsRow("Connect Google Drive", "Back up to and restore from your own Google Drive — only the backup files Crema creates (scope drive.file).", last = !ds.browserInstead) {
                                        CremaButton(onClick = { vm.drive.beginSignIn(openUrl) }, variant = CremaButtonVariant.Filled, icon = "cloud", enabled = ds.configured && !ds.busy, label = "Connect")
                                    }
                                }
                                if (ds.browserInstead) {
                                    CremaSettingsRow("Sign in with the browser instead", coffee.crema.drive.DRIVE_BROWSER_INSTEAD_HINT, last = true) {
                                        CremaButton(onClick = { vm.drive.signInWithBrowser(openUrl) }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", enabled = ds.configured && !ds.busy, label = "Browser")
                                    }
                                }
                            } else {
                                val lastBackupSub = ds.lastBackupAtMs
                                    ?.let { "Upload a fresh backup file to your Google Drive. Last backed up ${relativeAgo(it)}." }
                                    ?: "Upload a fresh backup file to your Google Drive."
                                CremaSettingsRow("Back up to Drive", listOfNotNull(ds.healthLine, lastBackupSub).joinToString(" ")) {
                                    // While its backup builds, Cancel, with how far it is (#310 P2a).
                                    val building = ui.backupProgress[coffee.crema.ui.BackupKind.DRIVE]
                                    if (ds.busy && building != null) {
                                        CremaButton(onClick = { vm.cancelBackup(coffee.crema.ui.BackupKind.DRIVE) }, variant = CremaButtonVariant.Outlined, icon = "x", label = "Cancel · ${building.shotsWritten} of ${building.shotsTotal}")
                                    } else {
                                        CremaButton(onClick = { vm.drive.backupNow() }, variant = CremaButtonVariant.Filled, icon = "cloud-arrow-up", enabled = !ds.busy, label = "Back up")
                                    }
                                }
                                CremaSettingsRow("Restore from Drive", DRIVE_RESTORE_HINT) {
                                    CremaButton(onClick = vm.drive::openBackupPicker, variant = CremaButtonVariant.Outlined, icon = "cloud-arrow-down", enabled = !ds.busy, label = "Restore…")
                                }
                                CremaSettingsRow("Automatic Drive backup", listOfNotNull(ds.autoBackupPaused, "Upload a fresh backup when the app opens, daily or weekly, so an uninstall can't take your data with it. Set how often in Storage and backups.").joinToString(" ")) {
                                    CremaSwitch(ui.autoDriveBackup, vm::setAutoDriveBackup)
                                }
                                CremaSettingsRow("Disconnect", "Forget the Google Drive connection on this device.", last = true) {
                                    CremaButton(onClick = { vm.drive.disconnect() }, variant = CremaButtonVariant.Outlined, icon = "sign-out", enabled = !ds.busy, label = "Disconnect")
                                }
                            }
                        }
                        SetGroup("Storage and backups") {
                            coffee.crema.ui.components.StorageBackupsRows(vm, ui, ui.drive)
                        }
                        SetGroup("Local export") {
                            CremaSettingsRow(
                                "History export",
                                "One-shot download of your entire shot history as JSON. Useful for spreadsheets and other tools.",
                                last = true,
                            ) {
                                // Each shot is read whole first (#310 P4a), off the main thread.
                                val exportScope = androidx.compose.runtime.rememberCoroutineScope()
                                CremaButton(onClick = { exportScope.launch { confirm.launchSave("crema-history.crema.jsonl", vm.shotsJson(null)) } }, variant = CremaButtonVariant.Outlined, icon = "download-simple", label = "Export")
                            }
                        }
                        // Other integrations — the web's stub trio, disabled until real.
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            Eyebrow("Other integrations")
                            Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                OtherIntegrationCard(
                                    icon = "chats-circle",
                                    title = "DecentForum",
                                    sub = "Share a profile from the library straight to a forum post.",
                                    buttonIcon = "link",
                                    buttonLabel = "Connect",
                                    modifier = Modifier.weight(1f).fillMaxHeight(),
                                )
                                OtherIntegrationCard(
                                    icon = "cube",
                                    title = "Insight",
                                    sub = "Decent's profile marketplace. Import and rate profiles.",
                                    buttonIcon = "link",
                                    buttonLabel = "Connect",
                                    modifier = Modifier.weight(1f).fillMaxHeight(),
                                )
                                OtherIntegrationCard(
                                    icon = "house",
                                    title = "Home automation",
                                    sub = "Publish the DE1 to your MQTT broker: Home Assistant, openHAB, Node-RED.",
                                    buttonIcon = "gear-six",
                                    buttonLabel = "Open",
                                    modifier = Modifier.weight(1f).fillMaxHeight(),
                                    onClick = { active = HOME_AUTOMATION },
                                )
                            }
                        }
                    }
                    HOME_AUTOMATION -> {
                        androidx.activity.compose.BackHandler { active = "sharing" }
                        CremaButton(onClick = { active = "sharing" }, variant = CremaButtonVariant.Text, icon = "arrow-left", label = "Sharing")
                        SetHead("Third-party", "Home automation", coffee.crema.ui.components.HOME_AUTOMATION_SUB)
                        coffee.crema.ui.components.HomeAutomationPage(vm, ui) { title, content -> SetGroup(title, content) }
                    }
                    "calibration" -> {
                        SetHead("Accuracy", "Calibration", "Advanced — only adjust against a known reference.")
                        SetGroup("Sensor calibration") {
                            // Temperature and pressure calibration (#631), web's rows.
                            coffee.crema.ui.components.CalibrationSensorRows(vm, ui, connected)
                        }
                        // Flow calibration (#674, spec §9.4). The Machine default
                        // keeps its STAGED draft and type-to-confirm (stray taps
                        // must not silently re-calibrate); on a managed machine it
                        // is the default for profiles without their own value.
                        val flowView = flowCalUi.view
                        val mult = (if (flowView?.managed == true) flowView.machineDefault?.let { it.toInt() / 1000.0 } else null)
                            ?: flowMultiplierValue(ui.de1MachineInfo) ?: 1.0
                        var flowDraft by remember(mult) { mutableStateOf(mult) }
                        val flowDirty = kotlin.math.abs(flowDraft - mult) > 0.0001
                        val flowMax = (flowView?.cap?.toInt() ?: 2000) / 1000.0
                        val flowGate = ui.gate(Setting.FLOW_MULTIPLIER)
                        SetGroup("Flow calibration") {
                            FlowCalMachineRows(
                                flow = flowCalUi,
                                connected = connected,
                                scaleConnected = scaleConnected,
                                gate = flowGate,
                                onSwitch = vm.flowCal::setSwitch,
                                remoteNote = "Change on ${ui.remoteHubLabel()}",
                            ) {
                                CremaSettingsRow("Machine default", "The multiplier for profiles without their own value.", needsConnection = !connected, gate = flowGate) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                        CremaStepper(
                                            value = flowDraft, unit = "×", step = 0.01, min = 0.35, max = flowMax,
                                            fmt = { fmt("%.2f", it) }, style = CremaStepperStyle.Bare,
                                            onChange = { flowDraft = it },
                                        )
                                        CremaButton(
                                            onClick = { confirm.pendingFlowMultiplier = flowDraft.toFloat() },
                                            variant = CremaButtonVariant.Filled,
                                            enabled = connected && flowDirty,
                                            label = "Apply",
                                        )
                                        CremaButton(
                                            onClick = { confirm.pendingFlowMultiplier = 1.0f },
                                            variant = CremaButtonVariant.Outlined,
                                            enabled = connected && kotlin.math.abs(mult - 1.0) > 0.0001,
                                            label = "Reset to ×1.00",
                                        )
                                    }
                                }
                            }
                        }
                        if (flowView?.machine == coffee.crema.core.FlowCalMachine.Ready) {
                            SetGroup("Profiles") {
                                FlowCalProfileRows(
                                    flow = flowCalUi,
                                    library = ui.profiles.map { it.id to it.name },
                                    nameOf = { id -> ui.profiles.firstOrNull { it.id == id }?.name ?: "a profile" },
                                    onOpen = vm.flowCal::open,
                                )
                            }
                        }
                    }
                    "advanced" -> {
                        SetHead("Power user", "Advanced", "Telemetry tuning, developer tools, and destructive resets.")
                        SetGroup("Telemetry") {
                            // AC mains frequency override — the toggle reflects the
                            // user's OVERRIDE (auto/50/60), not the resolved value, so
                            // it stays on "Auto" once the detector locks a frequency.
                            val freqValue = when (ui.lineFreqOverride) {
                                50.0f -> "50"
                                60.0f -> "60"
                                else -> "auto"
                            }
                            // On Auto, poll the resolved Hz live for the hint (web parity).
                            if (connected && ui.lineFreqOverride == 0.0f) {
                                LaunchedEffect(Unit) { while (true) { vm.refreshLineFrequency(); delay(1000) } }
                            }
                            val detectedHz = ui.lineFreqHz?.takeIf { it > 0f }?.toInt()
                            val freqSub = if (ui.lineFreqOverride == 0.0f) {
                                "Auto-detected from the DE1's sample stream. " +
                                    (detectedHz?.let { "Currently locked at $it Hz." } ?: "Locks ~1s into the first shot.")
                            } else {
                                "Pinned at ${ui.lineFreqOverride.toInt()} Hz — switch to Auto to let the detector run."
                            }
                            CremaSettingsRow("AC mains frequency", freqSub, needsConnection = !connected, gate = ui.gate(Setting.LINE_FREQUENCY)) {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("auto", "Auto"), SegOption("50", "50 Hz"), SegOption("60", "60 Hz")),
                                    value = freqValue,
                                    // Auto commits directly; 50/60 stage a type-to-confirm
                                    // (web MainsConfirmModal parity).
                                    onChange = { if (it == "auto") vm.setLineFrequency(0.0f) else confirm.pendingLineFreq = it },
                                    enabled = connected,
                                    uniform = true,
                                )
                            }
                            // The core's trailing mean on the live chart, shared with web (X8, #630).
                            CremaSettingsRow("Smooth pressure curve", "Filter chart noise on the live readout.", last = true) { CremaSwitch(ui.smoothPressure != false, vm::setSmoothPressure) }
                        }
                        // Outgoing webhooks (#661): shared; only the DE1 holder sends.
                        SetGroup("Webhooks") { coffee.crema.ui.screens.WebhookSettingsRows(ui, vm, stacked = false) }
                        SetGroup("Diagnostics") {
                            // Web parity: a persisted toggle revealing the event log
                            // INLINE (web DebugPanel) rather than a separate screen.
                            // The full Phase-0 console stays reachable from the panel.
                            CremaSettingsRow(
                                "Show debug / event-log panel",
                                "Surfaces the raw BLE event log below.",
                            ) { CremaSwitch(ui.showDebugPanel, vm::setShowDebugPanel) }
                            if (ui.showDebugPanel) {
                                Column(
                                    Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Column(
                                        Modifier.fillMaxWidth()
                                            .height(280.dp)
                                            .clip(MaterialTheme.shapes.medium)
                                            .background(MaterialTheme.colorScheme.surfaceContainerLowest)
                                            .border(1.dp, MaterialTheme.colorScheme.outlineVariant, MaterialTheme.shapes.medium)
                                            .padding(12.dp)
                                            .verticalScroll(rememberScrollState()),
                                        verticalArrangement = Arrangement.spacedBy(2.dp),
                                    ) {
                                        LiveReadouts(vm.live) { live ->
                                            val lines = live.eventLog.takeLast(100)
                                            if (lines.isEmpty()) {
                                                Text("No events yet.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                            } else {
                                                lines.forEach { line ->
                                                    Text(
                                                        line,
                                                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = JetBrainsMono, fontSize = 10.sp),
                                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                                    )
                                                }
                                            }
                                        }
                                    }
                                    HistoryIndexDebugPanel(vm)
                                    CremaButton(onClick = { onNav("debug") }, variant = CremaButtonVariant.Text, icon = "bug", label = "Open full console")
                                }
                            }
                            CopyDiagnosticsRow(last = false)
                            WaterTrialRows(ui, vm)
                            coffee.crema.ui.components.SendLogsToDecentRow(vm, last = true)
                        }
                        SetGroup("Reconnects") { ReconnectTimelineList() }
                        // Live, no-restart picker (issue 13) — the same one the phone
                        // uses: Connect through a hub on the LAN, then Stop / Connect
                        // directly; on the hub, the remotes connected through it. Hub
                        // mode makes this tablet the hub, applied live.
                        SetGroup("Multi-device") {
                            HubModeRow(ui, device = "tablet", onHubMode = vm::setHubMode)
                            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                                MultiDeviceSection(
                                    ui = ui,
                                    onMirrorFrom = { host, port -> vm.switchToSecondary(host, port) },
                                    onStopMirroring = vm::switchToNormal,
                                    onConnectDirectly = vm::connectDirectly,
                                    onPairAgain = vm::pairAgain,
                                    onAllowLocalNetwork = vm::requestLocalNetwork,
                                    showHeader = false,
                                )
                            }
                        }
                        SetGroup("Multi-device — manual hub (debug)") {
                            // The manual hub address, in every role: it feeds the
                            // picker's manual row on an emulator or a network
                            // without NSD.
                            CremaSettingsRow("Hub host", "An IP, or 10.0.2.2 for an adb-forwarded emulator.") {
                                CremaTextField(
                                    value = ui.multiDevice.proxyPrimaryHost,
                                    onValueChange = vm::setProxyPrimaryHost,
                                    placeholder = "10.0.2.2",
                                    singleLine = true,
                                    modifier = Modifier.width(200.dp),
                                )
                            }
                            CremaSettingsRow("Hub port", "The relay port — see the hub's log line.", last = ui.multiDevice.proxyRole != "primary") {
                                CremaTextField(
                                    value = if (ui.multiDevice.proxyPrimaryPort > 0) ui.multiDevice.proxyPrimaryPort.toString() else "",
                                    onValueChange = { vm.setProxyPrimaryPort(it.filter(Char::isDigit).take(5).toIntOrNull() ?: 0) },
                                    placeholder = "8080",
                                    singleLine = true,
                                    modifier = Modifier.width(120.dp),
                                )
                            }
                            if (ui.multiDevice.proxyRole == "primary") {
                                CremaSettingsRow("Replay capture as DE1", "Emulator only: replay the newest recorded shot as a fake DE1 instead of live Bluetooth. Restart to apply.", last = true) {
                                    CremaSwitch(ui.multiDevice.replayPrimary, vm::setReplayPrimary)
                                }
                            }
                        }
                        SetGroup("Paired devices") {
                            // Relay v4 (spec §6.2, §6.4, §6.5): pairing, the paired
                            // devices and hubs, Forget and Reset, shared with the phone.
                            RelayPairingRows(ui, vm.relayPairingActions())
                        }
                        SetGroup("Service-grade") {
                            // Mains heater voltage — service-grade, gated behind a danger
                            // confirm (staged in pendingHeaterVoltage). Reflects the live
                            // HeaterVoltage register; the VM guards 120/230 again.
                            // null until the connected DE1 reports its mains voltage.
                            val hv = heaterVoltageValue(ui.de1MachineInfo)
                            CremaSettingsRow("Mains heater voltage", "Wrong voltage damages the heater — service only.", last = true, needsConnection = !connected, gate = ui.gate(Setting.HEATER_VOLTAGE)) {
                                CremaSegmentedButton(
                                    options = listOf(SegOption("120", "120 V"), SegOption("230", "230 V")),
                                    // No segment selected until the machine reports its voltage —
                                    // matches the "—" Heater-voltage readout, not a default of 230.
                                    value = hv ?: "",
                                    // Stages the type-to-confirm dialog; ignore re-taps on
                                    // the current value (web disables the matching button).
                                    onChange = { if (it != hv) confirm.pendingHeaterVoltage = it },
                                    enabled = connected,
                                    uniform = true,
                                )
                            }
                            // REMOVED: "Reset machine to factory" — there is no core /
                            // FFI method for a DE1 factory reset (verified), so a wired
                            // action is impossible; a dead button would be misleading.
                        }
                        SetGroup("Reset") {
                            CremaSettingsRow(resetPreferencesTitle(ui), "Restore Crema's settings to defaults.") { CremaButton(onClick = { confirm.confirmResetPrefs = true }, variant = CremaButtonVariant.Text, label = "Reset") }
                            CremaSettingsRow("Erase all data", "Delete every profile, bean and shot.", last = true) { CremaButton(onClick = { confirm.confirmErase = true }, variant = CremaButtonVariant.Text, danger = true, label = "Erase") }
                        }
                    }
                    "about" -> {
                        SetHead("About", "Crema", "A fast, native control surface for the Decent DE1 espresso machine.")
                        SetGroup("Version") {
                            val appVersion = run {
                                val ctx = androidx.compose.ui.platform.LocalContext.current
                                remember { runCatching { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName }.getOrNull() ?: "dev" }
                            }
                            CremaSettingsRow("App") { CremaMonoReadout(appVersion, color = MaterialTheme.colorScheme.onSurface) }
                            val coreVer = remember { runCatching { coffee.crema.core.coreVersion() }.getOrNull() ?: "—" }
                            CremaSettingsRow("Core") { CremaMonoReadout("de1-core v$coreVer · UniFFI", color = MaterialTheme.colorScheme.onSurface) }
                            CremaSettingsRow("Machine") { CremaMonoReadout("Decent DE1", color = MaterialTheme.colorScheme.onSurface) }
                            // On-demand release check (issue #36) — one tap, two
                            // GitHub API GETs; never automatic.
                            val upd = ui.updateInfo
                            CremaSettingsRow(
                                "Latest release",
                                when {
                                    upd == null -> "Compare this build against the newest stable and nightly on GitHub."
                                    upd.error != null -> "Check failed: ${upd.error}"
                                    coffee.crema.update.isSameBuild(appVersion, upd.latestNightly) ||
                                        coffee.crema.update.isSameBuild(appVersion, upd.latestStable) ->
                                        "You’re on the latest — this build is the newest available."
                                    else -> buildString {
                                        append("Stable ${upd.latestStable ?: "—"}")
                                        upd.stableAgeDays?.let { append(" · ${it}d ago") }
                                        append("  ·  Nightly ${upd.latestNightly ?: "—"}")
                                        upd.nightlyAgeDays?.let { append(" · ${it}d ago") }
                                    }
                                },
                            ) {
                                CremaButton(
                                    onClick = vm::checkForUpdates,
                                    variant = CremaButtonVariant.Outlined,
                                    icon = "arrow-circle-up",
                                    label = if (ui.updateCheckBusy) "Checking…" else "Check",
                                    enabled = !ui.updateCheckBusy,
                                )
                            }
                            CremaSettingsRow(
                                "Check automatically",
                                "Once a day, when the app opens. Shows a notification when a new build is available. Off = Crema never phones home.",
                                last = true,
                            ) { CremaSwitch(ui.autoUpdateCheck, vm::setAutoUpdateCheck) }
                        }
                        val aboutContext = androidx.compose.ui.platform.LocalContext.current
                        val openLink: (String) -> Unit = { url ->
                            aboutContext.startActivity(
                                android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(url)),
                            )
                        }
                        SetGroup("Project") {
                            CremaSettingsRow("Project repository", "Source, issues, and release notes.") {
                                CremaButton(onClick = { openLink("https://github.com/geota/crema") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Open")
                            }
                            CremaSettingsRow("Decent Espresso", "The folks who make the DE1.") {
                                CremaButton(onClick = { openLink("https://decentespresso.com") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Visit")
                            }
                            CremaSettingsRow("Visualizer", "Optional cloud sync for shots and beans.") {
                                CremaButton(onClick = { openLink("https://visualizer.coffee") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Visit")
                            }
                            CremaSettingsRow("Open-Meteo", "Weather on the screensaver. Data under CC BY 4.0.") {
                                CremaButton(onClick = { openLink("https://open-meteo.com") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Visit")
                            }
                            CremaSettingsRow("Wikipedia", "Headlines on the screensaver, shortened. Text under CC BY-SA 4.0.") {
                                CremaButton(onClick = { openLink("https://en.wikipedia.org/wiki/Portal:Current_events") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Visit")
                            }
                            CremaSettingsRow("pdf.maceiras.dev", "Also by the author — a browser-based PDF toolkit. Files never leave your device.", last = true) {
                                CremaButton(onClick = { openLink("https://pdf.maceiras.dev") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Visit")
                            }
                        }
                        // The Android shell's real dependency stack (web parity for the
                        // "Open source libraries" group, tablet-specific contents).
                        SetGroup("Open source libraries") {
                            val libs = listOf(
                                "Kotlin & Jetpack Compose" to "Language + UI toolkit",
                                "kotlinx.serialization / coroutines" to "JSON + structured concurrency",
                                "Nordic Kotlin-BLE-Library" to "The BLE stack under the DE1 link",
                                "UniFFI & JNA" to "Rust core bindings + FFI dispatch",
                                "Rust, serde, thiserror" to "The shared de1 core",
                                "Coil" to "Bean bag photo loading",
                                "phosphor-icon" to "Icon set (Compose ImageVectors)",
                                "Ktor" to "HTTP clients (Visualizer, Decent, update check) + LAN proxy WebSocket server & client",
                                "OkHttp" to "HTTP/2 transport under the Ktor clients",
                                "Decent de1app & reaprime" to "Protocol documentation lineage",
                            )
                            libs.forEachIndexed { i, (name, desc) ->
                                CremaSettingsRow(name, desc, last = i == libs.lastIndex) {}
                            }
                        }
                        SetGroup("Legal") {
                            // Shared with the web PWA, hosted at crema.maceiras.dev.
                            CremaSettingsRow("Terms of Service", "License, hardware-risk disclaimer, limitation of liability.") {
                                CremaButton(onClick = { openLink("https://crema.maceiras.dev/terms") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Read")
                            }
                            CremaSettingsRow("Privacy Policy", "No analytics or tracking. What Crema stores and which services it contacts.", last = true) {
                                CremaButton(onClick = { openLink("https://crema.maceiras.dev/privacy") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Read")
                            }
                        }
                    }
                }
            }
        }
    }
}

// ── Section nav pill ─────────────────────────────────────────────────────────
@Composable
private fun SetNavItem(icon: String, label: String, active: Boolean, onClick: () -> Unit) {
    val fg = if (active) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(999.dp))
            .background(if (active) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        PhIcon(icon, sizeDp = 20, tint = fg)
        Text(label, style = MaterialTheme.typography.titleSmall, color = fg)
    }
}

// ── Section header: eyebrow + serif title + sub ──────────────────────────────
@Composable
private fun SetHead(eyebrow: String, title: String, sub: String) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Eyebrow(eyebrow)
        Text(title, style = MaterialTheme.typography.headlineLarge, color = MaterialTheme.colorScheme.onSurface)
        Text(sub, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.widthIn(max = 560.dp))
    }
}

// ── A titled group card hosting a divider-separated row list ──────────────────
// Rows draw their own bottom divider unless they pass last=true (the proto's
// full-bleed dividers, not inter-row gaps).
@Composable
private fun SetGroup(title: String? = null, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (title != null) Eyebrow(title, Modifier.padding(start = 4.dp))
        CremaCard(Modifier.fillMaxWidth(), shape = RoundedCornerShape(16.dp)) {
            Column(Modifier.fillMaxWidth()) { content() }
        }
    }
}

// ── Machine hero — artwork well + info inner card + firmware inner card ──────
// Web .st-machinecard: grid 120px | 1fr | 280px, gap 24, padding 20×22. The two
// info panels share one inner-card treatment (tinted fill, hairline, 14dp pad,
// eyebrow at top, action pushed to the bottom) — the connection card neutral,
// the firmware card copper.
@Composable
private fun MachineHeroCard(
    connected: Boolean,
    stateLabel: String,
    firmware: String?,
    model: String?,
    board: String?,
    ble: String?,
    onConnect: () -> Unit,
    /** What the installed build means (core-classified; null only if the
     *  bridge call failed). */
    firmwareCopy: FirmwareCardCopy?,
    /** Opens the alpha firmware flow; null when the DE1 isn't connected. */
    onUpdateFirmware: (() -> Unit)? = null,
    /** A flash is in progress — the button leads. */
    firmwareBusy: Boolean = false,
) {
    // Machine info inner card — the neutral twin of the firmware card. The
    // outer sizing comes from the caller: weight(1f)+fillMaxHeight in the
    // wide row, fillMaxWidth in the compact stack.
    val infoPanel: @Composable (Modifier) -> Unit = { m ->
        Column(
            m
                    .clip(MaterialTheme.shapes.medium)
                    .background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.04f))
                    .border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = 0.08f), MaterialTheme.shapes.medium)
                    .padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    CremaStatusDot(connected)
                    Eyebrow(stateLabel, color = if (connected) CremaTheme.telemetry.success else MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (connected) {
                    Text("Decent DE1", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurface)
                }
                Column(Modifier.padding(top = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    HeroMeta("Firmware", firmware ?: "—")
                    HeroMeta("Model", model ?: "—")
                    HeroMeta("Board", board ?: "—")
                    HeroMeta("BLE", ble ?: "—")
                }
                Spacer(Modifier.weight(1f))
                CremaButton(
                    onClick = onConnect,
                    modifier = Modifier.fillMaxWidth(),
                    variant = if (connected) CremaButtonVariant.Tonal else CremaButtonVariant.Filled,
                    icon = if (connected) "link-break" else "bluetooth",
                    label = if (connected) "Disconnect" else "Connect",
                )
            }
    }
    // Firmware inner card — copper-tinted variant of the same shape.
    val firmwarePanel: @Composable (Modifier) -> Unit = { m ->
        Column(
                m
                    .clip(MaterialTheme.shapes.medium)
                    .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.06f))
                    .border(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.30f), MaterialTheme.shapes.medium)
                    .padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                    Eyebrow("Firmware", color = MaterialTheme.colorScheme.primary)
                    if (!connected) ConnectDe1Pill()
                }
                FirmwareCopyBody(firmwareCopy, pushActionDown = true, onUpdate = onUpdateFirmware, emphasize = firmwareBusy)
            }
    }
    CremaCard(Modifier.fillMaxWidth(), shape = RoundedCornerShape(16.dp)) {
        // Below ~1100 dp the three-panel row starved the weighted info column
        // (the 120 dp artwork + fixed 280 dp firmware card left it ~90 dp \u2014
        // "CONNECTED \u00b7 ES\u2026" truncated and the BLE address rendered one
        // character per line, issue #35's 8" reports). Compact stacks the two
        // panels full-width and drops the artwork well.
        val compactHero = coffee.crema.ui.windowContentDpSize().width.value < 1100
        if (compactHero) {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 22.dp, vertical = 20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                infoPanel(Modifier.fillMaxWidth())
                firmwarePanel(Modifier.fillMaxWidth())
            }
        } else {
            Row(
                // heightIn BEFORE the intrinsic height: IntrinsicSize.Min with a
                // weight(1f) child measures that child near zero width, so its
                // wrapped text can report a huge min height and stretch all three
                // panels (the "very tall boxes" of issue #35). The cap bounds the
                // stretch; normal content sits under it (280: room for the
                // firmware card's longest note plus its how-to-update line).
                Modifier.fillMaxWidth().heightIn(max = 280.dp).height(IntrinsicSize.Min).padding(horizontal = 22.dp, vertical = 20.dp),
                horizontalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                // Artwork well \u2014 page-dark fill, the stylised DE1 drawing centred.
                Box(
                    Modifier.width(120.dp).fillMaxHeight()
                        .clip(MaterialTheme.shapes.medium)
                        .background(MaterialTheme.colorScheme.surfaceContainerLowest)
                        .border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = 0.04f), MaterialTheme.shapes.medium),
                    contentAlignment = Alignment.Center,
                ) { De1Artwork(Modifier.size(width = 88.dp, height = 104.dp)) }
                infoPanel(Modifier.weight(1f).fillMaxHeight())
                firmwarePanel(Modifier.width(280.dp).fillMaxHeight())
            }
        }
    }
}

/** One sync-activity line (web BeanSyncSection log): direction glyph + name + ago + error. */
@Composable
private fun SyncLogRow(entry: coffee.crema.visualizer.SyncLogEntry, last: Boolean) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            // Destination tag — one log across Visualizer + Decent.
            Text(
                entry.destination.displayName,
                style = MaterialTheme.typography.labelSmall.copy(fontFamily = JetBrainsMono, fontSize = 10.sp),
                color = MaterialTheme.colorScheme.primary,
            )
            PhIcon(
                when (entry.direction) {
                    "pull" -> "cloud-arrow-down"
                    "push" -> "cloud-arrow-up"
                    "delete" -> "trash"
                    else -> "warning"
                },
                sizeDp = 14,
                tint = if (entry.error != null) Color(0xFFD26456) else MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                "${entry.entityLabel} · ${entry.name}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.weight(1f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                "${entry.direction} · ${coffee.crema.ui.relativeAgo(entry.at)}",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        entry.error?.let {
            Text(
                it,
                style = MaterialTheme.typography.labelSmall,
                color = Color(0xFFD26456),
                modifier = Modifier.padding(start = 24.dp, top = 2.dp),
            )
        }
    }
    if (!last) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f))
}

/** The "needs a connected DE1" pill on the firmware card head (web .fw-conn-pill). */
@Composable
private fun ConnectDe1Pill() {
    Box(
        Modifier
            .clip(RoundedCornerShape(999.dp))
            .border(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.45f), RoundedCornerShape(999.dp))
            .padding(horizontal = 8.dp, vertical = 2.dp),
    ) {
        Text(
            "CONNECT DE1",
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp, letterSpacing = 0.5.sp),
            color = MaterialTheme.colorScheme.primary,
        )
    }
}

/**
 * The stylised DE1 drawing — a 1:1 Canvas port of the web MachineSection's
 * inline SVG (viewBox 110×130): body shell, dark screen with the copper
 * status LED, group head, portafilter, drop shadow.
 */
@Composable
private fun De1Artwork(modifier: Modifier = Modifier) {
    val tint = MaterialTheme.colorScheme.onSurface
    val copper = MaterialTheme.colorScheme.primary
    androidx.compose.foundation.Canvas(modifier) {
        val sx = size.width / 110f
        val sy = size.height / 130f
        fun x(v: Float) = v * sx
        fun y(v: Float) = v * sy
        // Drop shadow first so the body sits on it.
        drawOval(
            color = Color.Black.copy(alpha = 0.4f),
            topLeft = androidx.compose.ui.geometry.Offset(x(55f - 32f), y(110f - 4f)),
            size = androidx.compose.ui.geometry.Size(x(64f), y(8f)),
        )
        // Body shell.
        drawRoundRect(
            color = Color(0xFF3A2A1D),
            topLeft = androidx.compose.ui.geometry.Offset(x(20f), y(20f)),
            size = androidx.compose.ui.geometry.Size(x(70f), y(80f)),
            cornerRadius = androidx.compose.ui.geometry.CornerRadius(x(6f)),
        )
        drawRoundRect(
            color = tint.copy(alpha = 0.18f),
            topLeft = androidx.compose.ui.geometry.Offset(x(20f), y(20f)),
            size = androidx.compose.ui.geometry.Size(x(70f), y(80f)),
            cornerRadius = androidx.compose.ui.geometry.CornerRadius(x(6f)),
            style = androidx.compose.ui.graphics.drawscope.Stroke(width = 1.dp.toPx()),
        )
        // Screen.
        drawRoundRect(
            color = Color(0xFF0D0907),
            topLeft = androidx.compose.ui.geometry.Offset(x(28f), y(28f)),
            size = androidx.compose.ui.geometry.Size(x(54f), y(34f)),
            cornerRadius = androidx.compose.ui.geometry.CornerRadius(x(3f)),
        )
        drawRoundRect(
            color = tint.copy(alpha = 0.12f),
            topLeft = androidx.compose.ui.geometry.Offset(x(28f), y(28f)),
            size = androidx.compose.ui.geometry.Size(x(54f), y(34f)),
            cornerRadius = androidx.compose.ui.geometry.CornerRadius(x(3f)),
            style = androidx.compose.ui.graphics.drawscope.Stroke(width = 1.dp.toPx()),
        )
        // Status LED.
        drawCircle(color = copper, radius = x(2f), center = androidx.compose.ui.geometry.Offset(x(55f), y(45f)))
        // Group head + portafilter.
        drawRoundRect(
            color = tint.copy(alpha = 0.18f),
            topLeft = androidx.compose.ui.geometry.Offset(x(42f), y(68f)),
            size = androidx.compose.ui.geometry.Size(x(26f), y(6f)),
            cornerRadius = androidx.compose.ui.geometry.CornerRadius(x(2f)),
        )
        drawRoundRect(
            color = tint.copy(alpha = 0.10f),
            topLeft = androidx.compose.ui.geometry.Offset(x(48f), y(74f)),
            size = androidx.compose.ui.geometry.Size(x(14f), y(20f)),
            cornerRadius = androidx.compose.ui.geometry.CornerRadius(x(2f)),
        )
    }
}

/** The Visualizer hero card (web .st-visualizer): glyph well | identity | actions. */
@Composable
private fun VisualizerHeroCard(
    vz: coffee.crema.visualizer.VisualizerSync.UiState,
    onSignIn: () -> Unit,
    onSignOut: () -> Unit,
    onForget: () -> Unit,
    onTest: () -> Unit,
    onOpenSite: () -> Unit,
) {
    CremaCard(Modifier.fillMaxWidth(), shape = RoundedCornerShape(16.dp)) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 22.dp, vertical = 20.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            // Glyph well — the copper pulse-curve mark.
            Box(
                Modifier.size(64.dp)
                    .clip(MaterialTheme.shapes.medium)
                    .background(MaterialTheme.colorScheme.surfaceContainerLowest)
                    .border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = 0.06f), MaterialTheme.shapes.medium),
                contentAlignment = Alignment.Center,
            ) { VisualizerGlyph(Modifier.size(40.dp)) }

            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                val eyebrow = when {
                    !vz.configured -> "OAuth not configured"
                    vz.needsReconnect -> "Sign-in ended"
                    !vz.signedIn -> "Not connected"
                    else -> buildString {
                        append("Connected")
                        vz.account?.let { a ->
                            append(" · ${a.name}")
                            append(if (a.public) " · public profile" else " · private")
                        }
                    }
                }
                Eyebrow(
                    eyebrow,
                    color = when {
                        vz.signedIn -> MaterialTheme.colorScheme.primary
                        vz.configured -> MaterialTheme.colorScheme.onSurfaceVariant
                        else -> Color(0xFFDBA764)
                    },
                )
                Text(
                    "visualizer.coffee",
                    style = MaterialTheme.typography.headlineSmall,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Text(
                    when {
                        !vz.configured -> "Build with -PvisualizerClientId=… (or put visualizerClientId in local.properties) to enable sync."
                        vz.needsReconnect -> VISUALIZER_RECONNECT_LINE
                        !vz.signedIn -> "Free community service for sharing and comparing espresso shots"
                        else -> "Signed in"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Row(
                    Modifier.clip(RoundedCornerShape(6.dp)).clickable(onClick = onOpenSite).padding(vertical = 4.dp, horizontal = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        "visualizer.coffee",
                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = JetBrainsMono, fontSize = 11.sp),
                        color = MaterialTheme.colorScheme.primary,
                    )
                    PhIcon("arrow-square-out", sizeDp = 11, tint = MaterialTheme.colorScheme.primary)
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (vz.signedIn) {
                    CremaButton(
                        onClick = onTest,
                        variant = CremaButtonVariant.Outlined,
                        icon = "plugs-connected",
                        enabled = !vz.busy,
                        label = if (vz.busy) "Testing…" else "Test",
                    )
                    CremaButton(onClick = onSignOut, variant = CremaButtonVariant.Text, danger = true, icon = "sign-out", label = "Disconnect")
                } else {
                    CremaButton(
                        onClick = onSignIn,
                        variant = CremaButtonVariant.Filled,
                        icon = "sign-in",
                        enabled = vz.configured && !vz.busy,
                        label = when {
                            vz.busy -> "Signing in…"
                            vz.needsReconnect -> "Reconnect"
                            else -> "Sign in"
                        },
                    )
                    if (vz.needsReconnect) {
                        CremaButton(onClick = onForget, variant = CremaButtonVariant.Text, label = "Forget")
                    }
                }
            }
        }
    }
}

/**
 * The Decent account card (#84) — same grammar as [VisualizerHeroCard]:
 * glyph · identity/status · actions. Signed out (or signing in again after the
 * login stopped working), the action column is the shared [DecentSignInForm]
 * (exchanged once for a server token; the password is never stored).
 */
@Composable
private fun DecentAccountCard(
    dc: coffee.crema.decent.DecentSync.UiState,
    connectedSerial: String?,
    serialOnAccount: Boolean?,
    onSignIn: (String, String) -> Unit,
    onSignOut: () -> Unit,
    onOpenSite: () -> Unit,
) {
    CremaCard(Modifier.fillMaxWidth(), shape = RoundedCornerShape(16.dp)) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 22.dp, vertical = 20.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            Box(
                Modifier.size(64.dp)
                    .clip(MaterialTheme.shapes.medium)
                    .background(MaterialTheme.colorScheme.surfaceContainerLowest)
                    .border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = 0.06f), MaterialTheme.shapes.medium),
                contentAlignment = Alignment.Center,
            ) { PhIcon("coffee", sizeDp = 34, tint = MaterialTheme.colorScheme.primary) }

            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Eyebrow(
                    when {
                        dc.needsReauth -> "Sign in again"
                        !dc.linked -> "Not linked"
                        else -> "Linked"
                    },
                    color = when {
                        dc.needsReauth -> Color(0xFFDBA764)
                        !dc.linked -> MaterialTheme.colorScheme.onSurfaceVariant
                        else -> MaterialTheme.colorScheme.primary
                    },
                )
                Text("Decent account", style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.onSurface)
                Text(
                    decentAccountSummary(dc, connectedSerial, serialOnAccount),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Row(
                    Modifier.clip(RoundedCornerShape(6.dp)).clickable(onClick = onOpenSite).padding(vertical = 4.dp, horizontal = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        "decentespresso.com shot history",
                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = JetBrainsMono, fontSize = 11.sp),
                        color = MaterialTheme.colorScheme.primary,
                    )
                    PhIcon("arrow-square-out", sizeDp = 11, tint = MaterialTheme.colorScheme.primary)
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (!dc.linked || dc.needsReauth) {
                    DecentSignInForm(dc = dc, onSignIn = onSignIn, fieldModifier = Modifier.width(240.dp))
                }
                if (dc.linked || dc.needsReauth) {
                    CremaButton(onClick = onSignOut, variant = CremaButtonVariant.Text, danger = true, icon = "sign-out", label = "Sign out")
                }
            }
        }
    }
}

/** The Visualizer pulse-curve glyph — a Canvas port of the web's inline SVG. */
@Composable
private fun VisualizerGlyph(modifier: Modifier = Modifier) {
    val copper = MaterialTheme.colorScheme.primary
    val tint = MaterialTheme.colorScheme.onSurface
    androidx.compose.foundation.Canvas(modifier) {
        val sc = size.width / 48f
        fun p(v: Float) = v * sc
        val path = androidx.compose.ui.graphics.Path().apply {
            moveTo(p(4f), p(36f))
            quadraticTo(p(12f), p(8f), p(24f), p(24f))
            // The SVG's T (smooth quadratic): control = reflection of (12,8) about (24,24).
            quadraticTo(p(36f), p(40f), p(44f), p(12f))
        }
        drawPath(
            path,
            color = copper,
            style = androidx.compose.ui.graphics.drawscope.Stroke(
                width = p(2.5f),
                cap = androidx.compose.ui.graphics.StrokeCap.Round,
            ),
        )
        drawCircle(color = copper, radius = p(3.5f), center = androidx.compose.ui.geometry.Offset(p(24f), p(24f)))
        drawCircle(color = tint.copy(alpha = 0.6f), radius = p(2.5f), center = androidx.compose.ui.geometry.Offset(p(44f), p(12f)))
        drawCircle(color = tint.copy(alpha = 0.6f), radius = p(2.5f), center = androidx.compose.ui.geometry.Offset(p(4f), p(36f)))
    }
}

/** One "Other integrations" stub card (web .st-otherint-card) — disabled until real. */
@Composable
private fun OtherIntegrationCard(
    icon: String,
    title: String,
    sub: String,
    buttonIcon: String,
    buttonLabel: String,
    modifier: Modifier = Modifier,
    /** Null: not built yet, so its button is disabled. */
    onClick: (() -> Unit)? = null,
) {
    CremaCard(modifier) {
        Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            PhIcon(icon, sizeDp = 22, tint = MaterialTheme.colorScheme.primary)
            Text(title, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurface)
            Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.weight(1f))
            CremaButton(onClick = { onClick?.invoke() }, variant = CremaButtonVariant.Outlined, icon = buttonIcon, label = buttonLabel, enabled = onClick != null)
        }
    }
}

@Composable
private fun HeroMeta(key: String, value: String) {
    // Web .st-machinecard-info-row: 72px key column, values stacked + aligned;
    // placeholder dashes render lighter so the empty stack reads uniform.
    val placeholder = value == "—"
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(key, style = MaterialTheme.typography.bodySmall.copy(fontSize = 11.sp), color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.7f), modifier = Modifier.width(72.dp))
        if (placeholder) {
            Text("—", style = MaterialTheme.typography.bodySmall.copy(fontSize = 11.sp), color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.7f))
        } else {
            CremaMonoReadout(value, color = MaterialTheme.colorScheme.onSurface)
        }
    }
}

// ── Maintenance row — icon + note + right metric + 6dp progress bar ──────────
// When [onMarkDone] is provided the row shows a trailing "Mark done" text button
// that rebaselines the matching counter; [due] flips the metric + bar to amber.
@Composable
private fun MaintenanceRow(
    icon: String,
    title: String,
    note: String,
    value: String,
    unit: String?,
    pct: Float,
    due: Boolean,
    last: Boolean = false,
    onMarkDone: (() -> Unit)? = null,
) {
    val accent = if (due) Color(0xFFDBA764) else MaterialTheme.colorScheme.primary
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            PhIcon(icon, sizeDp = 20, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(title, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface)
                    if (due) {
                        Text(
                            "Due",
                            style = MaterialTheme.typography.labelSmall,
                            color = Color(0xFFDBA764),
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(Color(0xFFDBA764).copy(alpha = 0.16f))
                                .padding(horizontal = 8.dp, vertical = 2.dp),
                        )
                    }
                }
                Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            CremaValueUnit(value, unit, valueSize = 15.sp, valueColor = if (due) accent else MaterialTheme.colorScheme.onSurface)
            if (onMarkDone != null) {
                CremaButton(onClick = onMarkDone, variant = CremaButtonVariant.Text, label = "Mark done")
            }
        }
        Box(Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(999.dp)).background(MaterialTheme.colorScheme.surfaceContainerHighest)) {
            Box(Modifier.fillMaxWidth(pct.coerceIn(0f, 1f)).height(6.dp).clip(RoundedCornerShape(999.dp)).background(accent))
        }
    }
    if (!last) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
}

// ── MMR raw → display scaling (the core surfaces RAW register words) ─────────
// Each helper reads de1MachineInfo[reg] (a raw UInt) and applies the
// per-register scaling the protocol defines, returning "—" when the register
// has not been read yet (disconnected, or the connect-time sweep reply hasn't
// landed). Ints are interpolated (never passed to String.format("%f")).

/** Machine-model id → marketing name, via core `machineModelName` (the firmware
 *  enum table — `1 = DE1` … `7 = DE1XXXL`, `"model N"` past the table) so web and
 *  Android render the same string. `—` only when the register is unread. */
internal fun machineModelLabel(info: Map<MmrRegister, UInt>): String =
    info[MmrRegister.MachineModel]?.let { machineModelName(it) } ?: "—"

/** CPU-board revision — raw is `version × 1000` (raw 1300 → "PCB v1.3"). The
 *  "PCB " prefix matches the web's machine readout. */
internal fun cpuBoardLabel(info: Map<MmrRegister, UInt>): String {
    val raw = info[MmrRegister.CpuBoardVersion]?.toInt() ?: return "—"
    // raw/1000 = major, (raw%1000)/100 = minor — interpolate Ints, no %f.
    return "PCB v${raw / 1000}.${(raw % 1000) / 100}"
}

/** The firmware card's body — headline, what it means
 *  ([coffee.crema.ui.firmwareCardCopy]) and "Update firmware…" (the alpha
 *  flow; [onUpdate] null = not connected). [pushActionDown] = the parent
 *  Column has a bounded height (the tablet card) and the button should sit at
 *  its bottom; it sits at the bottom right either way. [inlineAction] = the
 *  button shares the note's row (the phone, to keep the card short).
 *  [emphasize] = lead with the button (a flash is in progress). */
@Composable
internal fun ColumnScope.FirmwareCopyBody(
    copy: FirmwareCardCopy?,
    pushActionDown: Boolean = false,
    onUpdate: (() -> Unit)? = null,
    emphasize: Boolean = false,
    inlineAction: Boolean = false,
) {
    if (copy == null) return
    Text(copy.title, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurface)
    if (inlineAction && onUpdate != null) {
        // Phone: the note and the button share the last row, the button at the
        // bottom right, so the card stays a row shorter.
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(
                copy.note,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            FirmwareUpdateButton(copy, onUpdate, emphasize)
        }
        return
    }
    if (copy.note.isNotEmpty()) {
        Text(copy.note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (onUpdate == null) return
    if (pushActionDown) Spacer(Modifier.weight(1f)) else Spacer(Modifier.height(2.dp))
    FirmwareUpdateButton(copy, onUpdate, emphasize, Modifier.align(Alignment.End))
}

/** "Update firmware…" — filled when a newer build exists or a flash runs. */
@Composable
internal fun FirmwareUpdateButton(
    copy: FirmwareCardCopy,
    onUpdate: () -> Unit,
    emphasize: Boolean,
    modifier: Modifier = Modifier,
) {
    CremaButton(
        onClick = onUpdate,
        variant = if (copy.offerUpdate || emphasize) CremaButtonVariant.Filled else CremaButtonVariant.Tonal,
        icon = "download-simple",
        label = "Update firmware…",
        modifier = modifier,
    )
}

/**
 * DE1 firmware version as the web shows it — the MMR FirmwareVersion BUILD
 * NUMBER formatted "v<n>" (e.g. "v1352", web's `firmwareBuild`). Falls back to
 * the BLE Version-characteristic string ([fallback] = `ui.de1Firmware`, e.g.
 * "v0.0.598 (API 4)") until the build-number register lands, then "—".
 */
internal fun firmwareLabel(info: Map<MmrRegister, UInt>, fallback: String?): String =
    info[MmrRegister.FirmwareVersion]?.let { "v$it" } ?: fallback ?: "—"

/** Machine serial number — raw word, shown as-is. */
internal fun serialLabel(info: Map<MmrRegister, UInt>): String =
    info[MmrRegister.SerialNumber]?.let { "$it" } ?: "—"

/**
 * Decode the raw HeaterVoltage MMR word (0x803834) through the core's
 * `heaterVoltageFromRaw` (cohort review 2026-10-28, #2 N7). The firmware stamps
 * `+1000` on a user-committed value (1120 / 1230); the core strips it once and
 * buckets like reaprime, so a doubled marker (2120 — a machine set by an older
 * Crema build) is not recognised instead of reading "1120 V". 0 = firmware not
 * told yet; null = unread. Mirrors the web `heater-voltage.ts`.
 */
internal fun heaterVoltageLabel(info: Map<MmrRegister, UInt>): String {
    val raw = info[MmrRegister.HeaterVoltage] ?: return "\u2014"
    if (raw == 0u) return "Not set"
    return heaterVoltageFromRaw(raw)?.let { "$it V" } ?: "Not recognised \u2014 set it again"
}

/** The current heater-voltage selection ("120" / "230") for the segmented control; null when unread, not set or not recognised. */
internal fun heaterVoltageValue(info: Map<MmrRegister, UInt>): String? =
    info[MmrRegister.HeaterVoltage]?.takeIf { it != 0u }?.let { heaterVoltageFromRaw(it) }?.toString()

/** The one-line Settings notice for a DE1 on Decent's stolen-machine list. */
internal const val STOLEN_SERIAL_NOTICE = "This DE1's serial is on Decent's stolen-machine list"

/** Bengle cup-warmer plate present? Model >= 128 (core `has_cup_warmer`). */
internal fun hasCupWarmerPlate(info: Map<MmrRegister, UInt>): Boolean =
    info[MmrRegister.MachineModel]?.let { hasCupWarmer(it) } ?: false

/** Cup-warmer plate temperature (°C), or null when the register is unread. */
internal fun cupWarmerTempValue(info: Map<MmrRegister, UInt>): Int? =
    info[MmrRegister.CupWarmerTemp]?.toInt()

/** Flow-calibration multiplier — raw is `int(1000 × multiplier)` (raw 1000 → ×1.00). */
internal fun flowMultiplierValue(info: Map<MmrRegister, UInt>): Double? =
    info[MmrRegister.CalibrationFlowMultiplier]?.let { it.toInt() / 1000.0 }

/** Whether a Group Head Controller is fitted — a non-zero GhcInfo low byte (de1app Data0), matching
 *  de1app's `ghc_is_installed != 0` (de1_comms.tcl:827). Null when unread. */
internal fun ghcPresent(info: Map<MmrRegister, UInt>): Boolean? =
    info[MmrRegister.GhcInfo]?.let { (it.toInt() and 0xFF) != 0 }

/** The Settings GHC row's (label, sub-line): whether the app may start flows
 *  is the core's start policy (#653, `MainUiState.startPolicy`); "fitted" is
 *  [ghcPresent]. `GroupHeadOnly`: the firmware ignores app starts (UL safety —
 *  the app cannot override it). `Unknown`: GhcInfo not read yet. */
internal fun ghcStatus(ui: coffee.crema.ui.MainUiState): Pair<String, String> {
    val installed = ghcPresent(ui.de1MachineInfo) == true
    return when (ui.startPolicy) {
        coffee.crema.core.StartPolicy.Unknown ->
            "Not read" to "Reading the group head controller…"
        coffee.crema.core.StartPolicy.GroupHeadOnly ->
            "Required" to "Shots, steam, water and flush start at the group head: a tap in Crema lights the button there, then press it (a UL safety limit, set by the firmware)." +
                if (ui.waterStartsAfterShot()) " Hot water is the exception: for 5 seconds after a shot, a tap in Crema starts it at once." else ""
        coffee.crema.core.StartPolicy.AppStart ->
            if (installed) "Installed" to "A group head controller is fitted. Crema can still start shots directly."
            else "Not installed" to "No group head controller is fitted to this machine."
    }
}
