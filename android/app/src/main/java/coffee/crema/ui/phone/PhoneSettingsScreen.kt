package coffee.crema.ui.phone

import kotlinx.coroutines.launch
import coffee.crema.visualizer.pullWaitingLine
import coffee.crema.ui.activeGrinder
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.CoreBounds
import coffee.crema.ui.RelayPairingRows
import coffee.crema.ui.maintenanceRunText
import coffee.crema.ui.maintenanceRunAllowed
import coffee.crema.ui.fmt
import coffee.crema.ui.steamEcoSub
import coffee.crema.ui.relativeAgo
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import kotlinx.coroutines.delay
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import coffee.crema.visualizer.entityLabel
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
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
import coffee.crema.ui.formatTemp
import coffee.crema.ui.components.*
import coffee.crema.settings.Setting
import coffee.crema.ui.gate
import coffee.crema.ui.resetPreferencesTitle
import coffee.crema.ui.phone.components.*
import coffee.crema.ui.screens.cleanRow
import coffee.crema.ui.screens.screenRow
import coffee.crema.ui.screens.burrRows
import coffee.crema.ui.liveGrinders
import coffee.crema.ui.screens.HOME_AUTOMATION
import coffee.crema.ui.screens.SettingsConfirmDialogs
import coffee.crema.ui.screens.cpuBoardLabel
import coffee.crema.ui.screens.rememberSettingsConfirmState
import coffee.crema.ui.screens.descaleRow
import coffee.crema.ui.screens.filterRow
import coffee.crema.ui.screens.cupWarmerTempValue
import coffee.crema.ui.screens.flowMultiplierValue
import coffee.crema.ui.components.FlowCalMachineRows
import coffee.crema.ui.remoteHubLabel
import coffee.crema.ui.components.FlowCalProfileRows
import coffee.crema.ui.screens.ghcStatus
import coffee.crema.ui.screens.STOLEN_SERIAL_NOTICE
import coffee.crema.ui.screens.hasCupWarmerPlate
import coffee.crema.ui.screens.firmwareLabel
import coffee.crema.ui.screens.FirmwareCopyBody
import coffee.crema.ui.rememberFirmwareCardCopy
import coffee.crema.core.MmrRegister
import coffee.crema.ui.screens.heaterVoltageLabel
import coffee.crema.ui.screens.heaterVoltageValue
import coffee.crema.ui.screens.machineModelLabel
import coffee.crema.ui.screens.serialLabel
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.screens.HistoryIndexDebugPanel
import coffee.crema.ui.theme.JetBrainsMono

/*
 * PhoneSettingsScreen — the handset Settings (port of
 * prototype/phone/phone-settings.jsx), wired to LIVE state.
 *
 * The tablet two-pane collapses to a section LIST (machine hero + grouped push
 * rows) that pushes a detail view as INTERNAL state — the bottom bar stays, the
 * back arrow (and system back) return to the list. Every section's content is
 * the tablet's, rebuilt from the phone SettingsGroup/SettingsRow primitives
 * with identical ViewModel wiring.
 */

private val PHONE_SECTIONS = listOf(
    "Device" to listOf(
        Triple("machine", "sliders-horizontal", "Machine"),
        Triple("peripherals", "plugs-connected", "Peripherals"),
    ),
    "Brewing" to listOf(
        Triple("brew", "coffee", "Brew defaults"),
        Triple("water", "drop", "Water & maintenance"),
    ),
    "App" to listOf(
        Triple("notifications", "bell", "Notifications"),
        Triple("display", "monitor", "Display & units"),
        Triple("sharing", "share-network", "Sharing"),
    ),
    "Advanced" to listOf(
        Triple("calibration", "gauge", "Calibration"),
        Triple("advanced", "wrench", "Advanced"),
        Triple("about", "info", "About"),
    ),
)

@Composable
fun PhoneSettingsScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
    /** A section to open once (a Descale due tap opens "water", #825). */
    openSection: String? = null,
    onSectionOpened: () -> Unit = {},
) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val connected = ui.bleState == De1BleManager.State.READY
    val scaleConnected = ui.scaleState == ScaleBleManager.State.READY
    var section by rememberSaveable { mutableStateOf<String?>(null) }
    androidx.compose.runtime.LaunchedEffect(openSection) {
        if (openSection != null) {
            section = openSection
            onSectionOpened()
        }
    }

    // Staged destructive-action confirms + SAF export — shared with the tablet
    // shell (issue 27). Rows flip confirm.* flags; SettingsConfirmDialogs renders.
    val confirm = rememberSettingsConfirmState(vm)

    SettingsConfirmDialogs(confirm, vm, ui)

    // Local design-faithful prefs (pilled rows keep local state only).
    var density by rememberSaveable { mutableStateOf("comfortable") }
    var waterSource by rememberSaveable { mutableStateOf("filtered") }
    var hardnessPpm by rememberSaveable { mutableStateOf(68) }
    var tdsPpm by rememberSaveable { mutableStateOf(110) }

    val sectionTitle = mapOf(
        "machine" to "Machine", "peripherals" to "Peripherals", "notifications" to "Notifications", "brew" to "Brew defaults",
        "water" to "Water & maintenance", "display" to "Display & units", "sharing" to "Sharing",
        "calibration" to "Calibration", "advanced" to "Advanced", "about" to "About",
        HOME_AUTOMATION to "Home automation",
    )

    val current = section
    if (current != null) {
        // Home automation is a page under Sharing.
        val up = { section = if (current == HOME_AUTOMATION) "sharing" else null }
        BackHandler { up() }
        Scaffold(
            topBar = { CremaPhoneBackBar(title = sectionTitle[current] ?: "Settings", onBack = up) },
            containerColor = MaterialTheme.colorScheme.background,
        ) { inner ->
            Column(
                Modifier
                    .padding(inner)
                    .fillMaxSize()
                    // Per-section scroll (issue #123): a sub-page opened from
                    // here (Advanced → Debug) comes back where it was.
                    .verticalScroll(rememberScrollMemoryState("settings/section/$current"))
                    .padding(bottom = 24.dp),
            ) {
                // Phone settings render in the dense row layout; the tablet keeps
                // the default (roomy) — one CremaSettingsRow serves both (issue 26).
                CompositionLocalProvider(LocalSettingsRowDense provides true) {
                    // On a remote, each machine or session row gates itself
                    // through availability() (spec §7.6): no role checks here.
                    when (current) {
                        "machine" -> MachineSection(vm, ui.let { it }, connected, onConnect)
                        "peripherals" -> PeripheralsSection(vm, scaleConnected, ui.scaleName, ui.activeGrinder()?.name, onConnect, onOpenScale = { onNav("scale") }, scaleReconnecting = ui.scaleReconnecting, ui = ui)
                        "notifications" -> coffee.crema.ui.components.NotificationSettingsRows(vm, ui.notifications) { title, content ->
                            coffee.crema.ui.phone.components.SettingsGroup(title) { content() }
                        }
                        "brew" -> BrewDefaultsSection(vm, ui.let { it })
                        "water" -> WaterSection(
                            vm, ui.let { it }, connected,
                            onRunCycle = { confirm.pendingCycle = it },
                            waterSource = waterSource, onWaterSource = { waterSource = it },
                            hardnessPpm = hardnessPpm, onHardness = { hardnessPpm = it },
                            tdsPpm = tdsPpm, onTds = { tdsPpm = it },
                        )
                        "display" -> DisplaySection(
                            vm, ui.themeMode, ui.keepScreenOnBrew,
                            density, { density = it },
                            graphBehind = ui.graphBehind,
                            screensaverAfterMin = ui.screensaverAfterMin,
                            keepScreenAwake = ui.keepScreenAwake,
                            wakeMachineWithSaver = ui.wakeMachineWithSaver,
                            tempUnit = ui.tempUnit,
                            weightUnit = ui.weightUnit,
                            pressureUnit = ui.pressureUnit,
                            volumeUnit = ui.volumeUnit,
                            waterLevelUnit = ui.waterLevelUnit,
                        )
                        "sharing" -> SharingSection(vm, ui.let { it }, confirm.launchSave, confirm.launchSaveFile, confirm.launchRestore, confirm.launchDe1appImport, onResync = { confirm.pendingResync = true }, onHomeAutomation = { section = HOME_AUTOMATION })
                        HOME_AUTOMATION -> {
                            Text(
                                coffee.crema.ui.components.HOME_AUTOMATION_SUB,
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
                            )
                            coffee.crema.ui.components.HomeAutomationPage(vm, ui) { title, content ->
                                coffee.crema.ui.phone.components.SettingsGroup(title) { content() }
                            }
                        }
                        "calibration" -> CalibrationSection(
                            vm, ui.let { it }, connected,
                            onApplyFlow = { confirm.pendingFlowMultiplier = it },
                        )
                        "advanced" -> AdvancedSection(
                            vm, ui.let { it }, connected, onNav,
                            onStageLineFreq = { confirm.pendingLineFreq = it },
                            onStageHeaterVoltage = { confirm.pendingHeaterVoltage = it },
                            onResetPrefs = { confirm.confirmResetPrefs = true },
                            onErase = { confirm.confirmErase = true },
                        )
                        "about" -> AboutSection(vm, ui)
                    }
                }
            }
        }
        return
    }

    // ── Section list ─────────────────────────────────────────────────────────
    coffee.crema.ui.components.RefreshNotificationsOnResume(vm)
    Scaffold(
        topBar = { CremaPhoneTopBar(title = "Settings") },
        containerColor = MaterialTheme.colorScheme.background,
    ) { inner ->
        Column(
            Modifier
                .padding(inner)
                .fillMaxSize()
                // The section list keeps its place across a section round trip
                // (it leaves composition while a section is open) — issue #123.
                .verticalScroll(rememberScrollMemoryState("settings/sections"))
                .padding(horizontal = CremaEdge)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // Machine hero — pushes the Machine section.
            Surface(
                onClick = { section = "machine" },
                shape = RoundedCornerShape(CremaCardSpec.phoneRadius),
                color = MaterialTheme.colorScheme.surfaceContainer,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    Modifier.padding(16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    Surface(shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.surfaceContainerHighest, modifier = Modifier.size(56.dp)) {
                        Box(contentAlignment = Alignment.Center) {
                            PhIcon("sliders-horizontal", sizeDp = 26, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text("Decent DE1", style = MaterialTheme.typography.titleMedium)
                        LiveReadouts(vm.live) { live ->
                            Text(
                                if (connected) listOfNotNull(firmwareLabel(ui.de1MachineInfo, ui.de1Firmware).takeIf { it != "—" }?.let { "Firmware $it" }, live.headTemp?.let { formatTemp(it, ui.tempUnit) }).joinToString(" · ").ifEmpty { "Connected" }
                                else "Not connected",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            CremaStatusDot(connected)
                            Text(
                                if (connected) "Connected" else "Tap to connect",
                                style = MaterialTheme.typography.labelMedium,
                                color = if (connected) CremaTheme.telemetry.success else MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                    PhIcon("caret-right", sizeDp = 18, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }

            PHONE_SECTIONS.forEach { (group, items) ->
                Text(
                    group.uppercase(),
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.5.sp, letterSpacing = 0.7.sp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(start = 4.dp, top = 10.dp),
                )
                items.forEach { (id, icon, title) ->
                    val sub = when (id) {
                        "machine" -> if (connected) listOfNotNull("DE1", "connected", firmwareLabel(ui.de1MachineInfo, ui.de1Firmware).takeIf { it != "—" }?.let { "FW $it" }).joinToString(" · ") else "Not connected"
                        "peripherals" -> if (scaleConnected) (ui.scaleName ?: "Scale connected") else "Scale, grinder"
                        "notifications" -> when {
                            !ui.notifications.kindsEnabled -> "Off"
                            ui.notifications.backgroundWakeShown -> "Background wake updates"
                            else -> "Background wake updates off"
                        }
                        "brew" -> "Targets, shot behaviour"
                        "water" -> "Tank, cycles, reminders"
                        "display" -> "Theme, density, units"
                        "sharing" -> if (ui.visualizer.signedIn) "Visualizer · ${ui.visualizer.account?.name ?: "signed in"}" else "Visualizer account, sync"
                        "calibration" -> "Sensor offsets"
                        "advanced" -> "Telemetry, diagnostics, resets"
                        else -> "Version, licenses"
                    }
                    CremaPushRow(icon = icon, title = title, sub = sub, onClick = { section = id })
                }
            }
        }
    }
}

/* ───────────────────────── section bodies ──────────────────────────────── */

@Composable
private fun MachineSection(
    vm: MainViewModel,
    ui: coffee.crema.ui.MainUiState,
    connected: Boolean,
    onConnect: (String) -> Unit,
) {
    val firmwareFlow by vm.firmware.ui.collectAsStateWithLifecycle()
    // Machine hero (proto .pst-mhero): icon + state + identity key-values.
    Column(Modifier.padding(horizontal = CremaEdge, vertical = 8.dp)) {
        Surface(shape = RoundedCornerShape(CremaCardSpec.phoneRadius), color = MaterialTheme.colorScheme.surfaceContainer, modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    CremaStatusDot(connected)
                    Text(
                        if (connected) "Connected · ${ui.machineState ?: "syncing…"}" else "Not connected",
                        style = MaterialTheme.typography.labelLarge,
                        color = if (connected) CremaTheme.telemetry.success else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Text("DE1 · Crema", style = MaterialTheme.typography.titleMedium)
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    HeroKV("Firmware", if (connected) firmwareLabel(ui.de1MachineInfo, ui.de1Firmware) else "—")
                    HeroKV("Model", if (connected) machineModelLabel(ui.de1MachineInfo) else "—")
                    HeroKV("Board", if (connected) cpuBoardLabel(ui.de1MachineInfo) else "—")
                    HeroKV("BLE", if (connected) (ui.de1BluetoothAddress ?: "Paired") else "—")
                }
                // Firmware: what the installed build means + how to update
                // today (core-classified; tablet hero-card parity).
                rememberFirmwareCardCopy(ui.de1MachineInfo[MmrRegister.FirmwareVersion], connected)?.let { copy ->
                    Column(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.06f))
                            .border(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.30f), RoundedCornerShape(12.dp))
                            .padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Eyebrow("Firmware", color = MaterialTheme.colorScheme.primary)
                        // The button sits at the bottom right, beside the note.
                        FirmwareCopyBody(
                            copy,
                            onUpdate = if (connected || firmwareFlow.status != null) ({ vm.firmware.open() }) else null,
                            emphasize = firmwareFlow.status != null,
                            inlineAction = true,
                        )
                    }
                }
                CremaButton(
                    onClick = { onConnect("machine") },
                    variant = if (connected) CremaButtonVariant.Tonal else CremaButtonVariant.Filled,
                    icon = if (connected) "bluetooth-slash" else "bluetooth",
                    label = if (connected) "Disconnect" else "Connect DE1",
                    modifier = Modifier.fillMaxWidth(),
                )
                // Another hub holds the machine: say how to get it here.
                if (!connected) HubHoldsMachineNotice(ui, onConnectThrough = vm::switchToSecondary)
            }
        }
        if (!connected && ui.de1Reconnecting) {
            ReconnectingNotice("DE1", onRetry = { vm.retryReconnectNow(true) }, modifier = Modifier.padding(top = 8.dp))
        }
    }
    SettingsGroup("Connection") {
        // The one reconnect control: the remembered DE1 and Forget.
        RememberedDeviceRow("DE1", ui.rememberedDe1Address != null, vm::forgetDe1)
        // Screen-off keep-alive (#65): keeps the link + reconnect loop alive
        // with the screen off — engages only while charging; turning it on
        // sets up Android's "nearby" association once.
        CremaSettingsRow("Keep connected in the background", KEEP_CONNECTED_HINT) {
            CremaSwitch(ui.keepConnectedScreenOff, vm::setKeepConnectedScreenOff)
        }
        // Tablet charging from the DE1's USB port (Decenza BatteryManager modes; default Always on, as decaid):
        // core decides from the tablet battery on connect and every minute after;
        // an explicit disconnect always leaves it on.
        CremaSettingsRow("Tablet charging", "For a tablet powered from the DE1's USB port. Always (the default) never switches the port off; Smart keeps the battery between 55 and 65 %, High between 90 and 95 %.", stacked = true) {
            CremaSegmentedButton(
                options = listOf(SegOption("smart", "Smart"), SegOption("smartHigh", "High"), SegOption("alwaysOn", "Always")),
                value = ui.usbChargingMode,
                onChange = vm::setUsbChargingMode,
            )
        }
        // Fan threshold is REAL: written now + re-seeded on every connect (the
        // DE1 forgets it across power cycles, #31). Commit goes through a
        // confirm dialog — an expert setting, Decenza-style.
        CremaSettingsRow("Fan on above", "Internal temperature that turns the case fan on. Higher = quieter idle; 0 = always on.", stacked = true, gate = ui.gate(Setting.FAN_THRESHOLD)) {
            var pendingFan by remember { mutableStateOf<Float?>(null) }
            CremaSlider(
                value = ui.fanThresholdC,
                min = 0f, max = 60f, step = 1f,
                fmt = { if (it <= 0f) "Always on" else fmt("%.0f °C", it) },
                onCommit = { pendingFan = it },
                modifier = Modifier.fillMaxWidth(),
            )
            pendingFan?.let { v ->
                CremaConfirmDialog(
                    title = "Change fan threshold?",
                    body = if (v <= 0f) {
                        "The case fan cools the DE1’s electronics. Setting 0 keeps it running whenever the machine is on. Written to the machine now and re-applied on every connect."
                    } else {
                        "The case fan cools the DE1’s electronics. Above ${fmt("%.0f", v)} °C the fan turns on — a higher threshold runs it less (quieter) but the electronics run warmer. Written to the machine now and re-applied on every connect."
                    },
                    confirmLabel = if (v <= 0f) "Set to always on" else "Set to ${fmt("%.0f", v)} °C",
                    onConfirm = { vm.setFanThreshold(v); pendingFan = null },
                    onDismiss = { pendingFan = null },
                )
            }
        }
        // GHC status is READ-ONLY (machine-owned GhcInfo 0x80381C; audit F2/F3).
        val (ghcLabel, ghcSub) = ghcStatus(ui)
        CremaSettingsRow("Group Head Controller (GHC)", ghcSub, last = true, needsConnection = !connected) {
            CremaMonoReadout(ghcLabel, strong = true)
        }
    }
    // Machine sleep: the core's idle-sleep timer (de1app "Cool down after",
    // Decenza autoSleepMinutes) and sleep-on-quit — same setting as the tablet.
    SettingsGroup("Machine sleep") {
        IdleSleepRow(ui.idleSleepMin, vm::setIdleSleepMin, CremaStepperStyle.BareCompact, ui.gate(Setting.IDLE_SLEEP))
        coffee.crema.ui.components.MachineScheduleRows(
            schedule = ui.machineSchedule,
            isBengle = coffee.crema.ui.screens.hasCupWarmerPlate(ui.de1MachineInfo),
            onChange = vm::setMachineSchedule,
            gate = ui.gate(Setting.MACHINE_SCHEDULE),
            hubLabel = ui.remoteHubLabel(),
        )
        // Quit ≠ background: the swipe-away signal rides a tiny service's
        // onTaskRemoved (see QuitSleep) — best-effort, idle-only, primary-only.
        CremaSettingsRow("Sleep the DE1 when you quit Crema", "Swiping Crema out of recents puts an idle machine to sleep straight away (best effort). Just switching apps never sleeps it.", last = true) {
            CremaSwitch(ui.sleepOnQuit, vm::setSleepOnQuit)
        }
    }
    SettingsGroup("Identity") {
        CremaSettingsRow("Model") { CremaMonoReadout(machineModelLabel(ui.de1MachineInfo), strong = true) }
        // Non-blocking notice when Decent lists this serial as stolen.
        CremaSettingsRow("Serial number", if (ui.serialStolen) STOLEN_SERIAL_NOTICE else null) { CremaMonoReadout(serialLabel(ui.de1MachineInfo), strong = true) }
        CremaSettingsRow("CPU board") { CremaMonoReadout(cpuBoardLabel(ui.de1MachineInfo), strong = true) }
        CremaSettingsRow("Firmware") { CremaMonoReadout(firmwareLabel(ui.de1MachineInfo, ui.de1Firmware), strong = true) }
        CremaSettingsRow("Heater voltage", last = true) { CremaMonoReadout(heaterVoltageLabel(ui.de1MachineInfo), strong = true) }
    }
    SettingsGroup("Diagnostics") {
        CremaSettingsRow("Connection state") { CremaMonoReadout(if (!connected) "Disconnected" else if (ui.machineStateName == null) "Syncing…" else "Ready", strong = true) }
        CremaSettingsRow("GATT verified") { CremaStatusDot(connected) }
        CremaSettingsRow("Machine state", last = ui.machineError == null) { CremaMonoReadout(ui.machineState ?: "—", strong = true) }
        // Readable error copy (core `subStateErrorMessage`, web parity), only while erroring.
        ui.machineError?.let { err ->
            CremaSettingsRow("Machine error", last = true) { CremaMonoReadout(err, strong = true, color = MaterialTheme.colorScheme.error) }
        }
    }
    if (hasCupWarmerPlate(ui.de1MachineInfo)) {
        SettingsGroup("Cup warmer") {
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
                    fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact,
                    onChange = { if (connected) vm.setCupWarmerTemp(it.toInt()) },
                )
            }
        }
    }
}

@Composable
private fun PeripheralsSection(
    vm: MainViewModel,
    scaleConnected: Boolean,
    scaleName: String?,
    /** Brew's grinder (on a remote, the hub's); the settings `grinderModel` is retired (#488). */
    activeGrinder: String?,
    onConnect: (String) -> Unit,
    onOpenScale: () -> Unit,
    scaleReconnecting: Boolean = false,
    ui: coffee.crema.ui.MainUiState? = null,
) {
    SettingsGroup("Connected devices") {
        CremaSettingsRow(
            "Scale",
            if (scaleConnected) "${scaleName ?: "Connected"} · manage on the Scale page."
            else if (scaleReconnecting) "Reconnecting…"
            else "Stop-on-weight & auto-tare need a scale.",
            last = ui == null,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                CremaStatusDot(scaleConnected)
                if (scaleConnected) {
                    CremaButton(onClick = onOpenScale, variant = CremaButtonVariant.Outlined, label = "Open")
                } else if (scaleReconnecting) {
                    RetryNowPill(onRetry = { vm.retryReconnectNow(false) })
                } else {
                    CremaButton(onClick = { onConnect("scale") }, variant = CremaButtonVariant.Outlined, icon = "bluetooth", label = "Pair")
                }
            }
        }
        if (ui != null) {
            RememberedDeviceRow("scale", ui.rememberedScaleAddress != null, vm::forgetScale, last = true)
        }
    }
    SettingsGroup("Grinder") {
        // Grinders, and the connected one, are Devices → Grinder's now (#488).
        CremaSettingsRow("Grinders", coffee.crema.ui.grindersSettingsLine(activeGrinder), last = true) {
            CremaButton(onClick = { vm.openDevicesTab("grinder"); onOpenScale() }, variant = CremaButtonVariant.Outlined, label = "Devices")
        }
    }
}

@Composable
private fun BrewDefaultsSection(vm: MainViewModel, ui: coffee.crema.ui.MainUiState) {
    val flowCalUi by vm.flowCal.ui.collectAsStateWithLifecycle()
    SettingsGroup("Targets") {
        val setDefs = { d: Float, r: Float, t: Float, p: Float -> vm.setBrewDefaults(d, r, t, p) }
        val dD = ui.defaultDoseG; val dR = ui.defaultRatio; val dT = ui.defaultBrewTempC; val dP = ui.defaultPreinfuseS
        CremaSettingsRow("Default dose", "Starting dose for a fresh shot.") {
            CremaStepper(value = dD.toDouble(), unit = "g", step = 0.1, min = 5.0, max = 30.0, fmt = { fmt("%.1f", it) }, style = CremaStepperStyle.BareCompact, onChange = { setDefs(it.toFloat(), dR, dT, dP) })
        }
        CremaSettingsRow("Default ratio", "Target brew ratio (yield ÷ dose).") {
            CremaStepper(value = dR.toDouble(), unit = null, step = 0.1, min = 1.0, max = 5.0, fmt = { fmt("1:%.1f", it) }, style = CremaStepperStyle.BareCompact, onChange = { setDefs(dD, it.toFloat(), dT, dP) })
        }
        CremaSettingsRow("Default brew temp", "Starting group temperature.") {
            CremaStepper(value = dT.toDouble(), unit = "°C", step = 0.5, min = 80.0, max = 100.0, fmt = { fmt("%.1f", it) }, style = CremaStepperStyle.BareCompact, onChange = { setDefs(dD, dR, it.toFloat(), dP) })
        }
        CremaSettingsRow("Default pre-infusion", "Low-pressure soak before the main shot.", dot = true, dotOn = dP > 0f, onDot = { setDefs(dD, dR, dT, if (dP > 0f) 0f else 8f) }) {
            CremaStepper(value = dP.toDouble(), unit = "s", step = 1.0, min = 0.0, max = 60.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, onChange = { setDefs(dD, dR, dT, it.toFloat()) })
        }
        // Default barista (dye2 audit #1): stamped on each new shot and brew.
        CremaSettingsRow("Barista", "Saved on each new shot; change it per shot in History.", last = true) {
            CremaTextField(
                value = ui.baristaName,
                onValueChange = vm::setBaristaName,
                placeholder = "Your name",
                singleLine = true,
                modifier = Modifier.width(160.dp),
            )
        }
    }
    SettingsGroup("Shot behaviour") {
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
                fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact,
                onChange = { vm.setMaxShotDuration(it.toFloat()) },
            )
        }
        CremaSettingsRow("Group flush before each shot", "Stabilise the group temperature with a short flush. Runs only on machines that take Crema's start.", last = ui.waterFollow.setting?.shown != true, gate = ui.gate(Setting.PRE_FLUSH)) { CremaSwitch(ui.preFlush, vm::setPreFlush) }
        coffee.crema.ui.screens.WaterAfterShotRow(ui, vm, last = true)
    }
    // Steam dials + behaviour in one place (issue 43: the QC sheet was the
    // only surface for temp / time / flow). The dials are the SAME persisted
    // QC overrides — editing here or in Quick Controls stays in sync, writes
    // to the DE1 immediately, and re-seeds on every connect.
    SettingsGroup("Steam") {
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
                fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact,
                onChange = { vm.setQcSteamTemp(it.toFloat()) },
            )
        }
        CremaSettingsRow("Steam time", "How long the wand runs before stopping on its own.", gate = ui.gate(Setting.QC_STEAM_TIME)) {
            CremaStepper(
                value = ui.qcSteamTimeS.toDouble(), unit = "s", step = 1.0,
                min = QcSteam.MIN_TIME_S, max = QcSteam.MAX_TIME_S,
                fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact,
                onChange = { vm.setQcSteamTime(it.toFloat()) },
            )
        }
        CremaSettingsRow("Steam flow", "Wand flow rate — lower for slower, gentler texturing.", gate = ui.gate(Setting.QC_STEAM_FLOW)) {
            CremaStepper(
                value = ui.qcSteamFlowMlS.toDouble(), unit = "ml/s", step = 0.1,
                min = QcSteam.MIN_FLOW_ML_S, max = QcSteam.MAX_FLOW_ML_S,
                fmt = { fmt("%.1f", it) }, style = CremaStepperStyle.BareCompact,
                onChange = { vm.setQcSteamFlow(it.toFloat()) },
            )
        }
        CremaSettingsRow("Group flush after steam", "Rinse the group head after steaming — keeps the brew path fresh if you steam before the shot. Runs only on machines that take Crema's start. The wand's own quick purge is the machine's — see two-tap steam stop.", gate = ui.gate(Setting.STEAM_PURGE)) { CremaSwitch(ui.steamPurge, vm::setSteamPurge) }
        CremaSettingsRow("Two-tap steam stop", "First stop tap ends steaming without the wand's auto-purge; tap again to purge. Written to the machine.", gate = ui.gate(Setting.STEAM_TWO_TAP)) { CremaSwitch(ui.steamTwoTap, vm::setSteamTwoTap) }
        CremaSettingsRow("Steam eco", steamEcoSub(ui.tempUnit), last = true, gate = ui.gate(Setting.STEAM_ECO)) { CremaSwitch(ui.steamEco, vm::setSteamEco) }
    }
    SettingsGroup("Steam from milk weight") { coffee.crema.ui.screens.SteamFromMilkSettings(ui, vm, wide = false) }
}

@Composable
private fun WaterSection(
    vm: MainViewModel,
    ui: coffee.crema.ui.MainUiState,
    connected: Boolean,
    onRunCycle: (String) -> Unit,
    waterSource: String, onWaterSource: (String) -> Unit,
    hardnessPpm: Int, onHardness: (Int) -> Unit,
    tdsPpm: Int, onTds: (Int) -> Unit,
) {
    SettingsGroup("Tank") {
        LiveReadouts(vm.live) { live ->
            val mm = live.waterLevelMm
            val low = ui.refillSoon(live)
            // Unit-aware like every other tank readout (tablet parity — this row
            // used to hardcode raw sensor mm; see geota/crema#47).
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
                CremaMonoReadout(if (mm != null) "${tank.value} ${tank.unit}" else "—", color = if (low) Color(0xFFDBA764) else MaterialTheme.colorScheme.onSurface)
            }
        }
        // The machine's own refill threshold — written to the DE1, not an
        // app-side warning. See the tablet screen for the full rationale.
        CremaSettingsRow(
            "Refill at",
            "The level where the DE1 itself asks for water. Written to the machine; 5 mm matches de1app and Decenza.",
            gate = ui.gate(Setting.WATER_REFILL_POINT),
        ) {
            CremaStepper(
                value = ui.refillPointMm().toDouble(), unit = "mm", step = 1.0,
                min = REFILL_POINT_MIN_MM.toDouble(), max = REFILL_POINT_MAX_MM.toDouble(),
                fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact,
                onChange = { vm.setWaterRefillPointMm(it.toFloat()) },
            )
        }
        // Low-water warning (#33 follow-up): once-per-dip snackbar below this
        // level. Dialled in the user's tank unit (percent or ml); stored
        // canonical ml.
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
                    fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact,
                    onChange = { vm.setWaterWarnMl((it / 100.0 * TANK_FULL_ML_UI).toFloat()) },
                )
            } else {
                CremaStepper(
                    value = warnDial.toDouble(), unit = "ml",
                    step = 25.0, min = 25.0, max = 550.0,
                    fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact,
                    onChange = { vm.setWaterWarnMl(it.toFloat()) },
                )
            }
        }
    }
    SettingsGroup("Cycles") {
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
            CremaButton(onClick = { onRunCycle("descale") }, variant = CremaButtonVariant.Outlined, enabled = cycleReady, icon = "play", label = "Run")
        }
        CremaSettingsRow("Group clean", "Run the DE1's cleaning cycle.$cycleSub", needsConnection = !connected) {
            CremaButton(onClick = { onRunCycle("clean") }, variant = CremaButtonVariant.Outlined, enabled = cycleReady, icon = "play", label = "Run")
        }
        CremaSettingsRow("Steam rinse", "Flush the steam wand.$cycleSub", last = true, needsConnection = !connected) {
            CremaButton(onClick = { onRunCycle("steam-rinse") }, variant = CremaButtonVariant.Outlined, enabled = cycleReady, icon = "play", label = "Run")
        }
    }
    SettingsGroup("Reminders") {
        val ro = ui.maintenanceReadout
        val m = ui.maintenance
        val filter = ro?.filterRow(m)
        PMaintRow(
            title = "Water filter",
            note = filter?.note ?: "Awaiting data.",
            value = filter?.let { "${it.value}${it.unit}" } ?: "—",
            pct = filter?.pct ?: 0f,
            due = filter?.due ?: false,
            onMarkDone = { vm.markFilterCleaned() },
        )
        val descale = ro?.descaleRow(m)
        PMaintRow(
            title = "Descale",
            note = descale?.note ?: "Awaiting data.",
            value = descale?.let { "${it.value} ${it.unit}" } ?: "—",
            pct = descale?.pct ?: 0f,
            due = descale?.due ?: false,
            onMarkDone = { vm.markDescaled() },
        )
        val clean = ro?.cleanRow(m)
        PMaintRow(
            title = "Group clean",
            note = clean?.note ?: "Awaiting data.",
            value = clean?.let { "${it.value} ${it.unit}" } ?: "—",
            pct = clean?.pct ?: 0f,
            due = clean?.due ?: false,
            onMarkDone = { vm.markCleaned() },
        )
        val screen = ro?.screenRow()
        val burrs = ro.burrRows(ui.liveGrinders)
        PMaintRow(
            title = "Shower screen & gasket",
            note = screen?.note ?: "Awaiting data.",
            value = screen?.let { "${it.value} ${it.unit}" } ?: "—",
            pct = screen?.pct ?: 0f,
            due = screen?.due ?: false,
            onMarkDone = { vm.markScreenCleaned() },
            last = burrs.isEmpty(),
        )
        burrs.forEachIndexed { i, b ->
            PMaintRow(
                title = "Burrs · ${b.name}",
                note = b.row.note,
                value = "${b.row.value} ${b.row.unit}",
                pct = b.row.pct,
                due = b.row.due,
                onMarkDone = { vm.markBurrsReplaced(b.grinderId) },
                last = i == burrs.lastIndex,
            )
        }
    }
    SettingsGroup("Maintenance intervals") {
        val m2 = ui.maintenance
        // Arming switch + interval per reminder — off = never due (core rule).
        CremaSettingsRow("Filter capacity", "Litres before a filter change is due.") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                CremaSwitch(checked = m2.filterEnabled ?: true, onCheckedChange = { vm.setFilterReminderEnabled(it) })
                CremaStepper(value = m2.filterCapacityLitres, unit = "L", step = 5.0, min = 5.0, max = 500.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, enabled = m2.filterEnabled ?: true, onChange = { vm.setFilterCapacity(it) })
            }
        }
        CremaSettingsRow("Descale interval", "Litres of brew water between descales.") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                CremaSwitch(checked = m2.descaleEnabled ?: true, onCheckedChange = { vm.setDescaleReminderEnabled(it) })
                CremaStepper(value = m2.descaleIntervalLitres, unit = "L", step = 10.0, min = 10.0, max = 1000.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, enabled = m2.descaleEnabled ?: true, onChange = { vm.setDescaleInterval(it) })
            }
        }
        CremaSettingsRow("Clean cycle interval", "Hours of machine-on time between cleans.") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                CremaSwitch(checked = m2.cleanEnabled ?: true, onCheckedChange = { vm.setCleanReminderEnabled(it) })
                CremaStepper(value = m2.cleanIntervalHours, unit = "h", step = 1.0, min = 1.0, max = 500.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, enabled = m2.cleanEnabled ?: true, onChange = { vm.setCleanInterval(it) })
            }
        }
        val ro2 = ui.maintenanceReadout
        val burrs2 = ro2.burrRows(ui.liveGrinders)
        if (ro2 != null) {
            val shots = ro2.screenIntervalShots.toInt()
            val days = ro2.screenIntervalDays.toInt()
            CremaSettingsRow("Shower screen interval", "Shots or days, whichever comes first.", last = burrs2.isEmpty()) {
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    CremaSwitch(checked = ro2.screenEnabled, onCheckedChange = { vm.setScreenReminderEnabled(it) })
                    CremaStepper(value = shots.toDouble(), unit = "shots", step = 10.0, min = 5.0, max = 2000.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, enabled = ro2.screenEnabled, onChange = { vm.setScreenInterval(it.toInt(), days) })
                    CremaStepper(value = days.toDouble(), unit = "days", step = 1.0, min = 1.0, max = 365.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, enabled = ro2.screenEnabled, onChange = { vm.setScreenInterval(shots, it.toInt()) })
                }
            }
        }
        burrs2.forEachIndexed { i, b ->
            CremaSettingsRow("Burr life · ${b.name}", "Kilograms before new burrs are due.", last = i == burrs2.lastIndex) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CremaSwitch(checked = b.enabled, onCheckedChange = { vm.setBurrReminderEnabled(b.grinderId, it) })
                    CremaStepper(value = b.intervalKg, unit = "kg", step = 10.0, min = 10.0, max = 5000.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, enabled = b.enabled, onChange = { vm.setBurrInterval(b.grinderId, it) })
                }
            }
        }
    }
    SettingsGroup("Water chemistry") {
        CremaSettingsRow("Water source", "Tunes descale intervals.", soon = "WATER_SOURCE", stacked = true) {
            CremaSegmentedButton(
                options = listOf(SegOption("tap", "Tap"), SegOption("filtered", "Filtered"), SegOption("bottled", "Bottled"), SegOption("rpavlis", "RPavlis")),
                value = waterSource,
                onChange = onWaterSource,
                fillWidth = true,
            )
        }
        CremaSettingsRow("Hardness", "General hardness (GH).", soon = "WATER_HARDNESS") {
            CremaStepper(value = hardnessPpm.toDouble(), unit = "ppm", step = 1.0, min = 0.0, max = 500.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, onChange = { onHardness(it.toInt()) })
        }
        CremaSettingsRow("Total dissolved solids", "Measured TDS of your water.", last = true, soon = "WATER_TDS") {
            CremaStepper(value = tdsPpm.toDouble(), unit = "ppm", step = 1.0, min = 0.0, max = 1000.0, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BareCompact, onChange = { onTds(it.toInt()) })
        }
    }
}

@Composable
private fun DisplaySection(
    vm: MainViewModel,
    themeMode: String,
    keepScreenOnBrew: Boolean,
    density: String, onDensity: (String) -> Unit,
    graphBehind: coffee.crema.core.GraphBehind?,
    screensaverAfterMin: Int,
    keepScreenAwake: coffee.crema.core.KeepScreenAwake,
    wakeMachineWithSaver: Boolean,
    tempUnit: String,
    weightUnit: String,
    pressureUnit: String,
    volumeUnit: String,
    waterLevelUnit: String,
) {
    SettingsGroup("Appearance") {
        CremaSettingsRow("Theme", "Crema defaults to dark — the machine app is dark-skinned.", stacked = true) {
            CremaSegmentedButton(
                options = listOf(SegOption("light", "Light"), SegOption("dark", "Dark"), SegOption("system", "Auto")),
                value = if (themeMode in setOf("light", "dark", "system")) themeMode else "dark",
                onChange = vm::setThemeMode,
                fillWidth = true,
            )
        }
        CremaSettingsRow("Density", "Card padding and control sizing.", soon = "DENSITY", stacked = true) {
            CremaSegmentedButton(
                options = listOf(SegOption("compact", "Compact"), SegOption("comfortable", "Cozy")),
                value = density,
                onChange = onDensity,
                fillWidth = true,
            )
        }
        coffee.crema.ui.components.GraphBehindRow(graphBehind, vm::setGraphBehind, stacked = true)
    }
    SettingsGroup("Screensaver") {
        DisplayIdleRows(screensaverAfterMin, vm::setScreensaverAfterMin, keepScreenAwake, vm::setKeepScreenAwake, CremaStepperStyle.BareCompact)
        coffee.crema.ui.components.SaverSettingsRows(vm.saver, CremaStepperStyle.BareCompact)
        CremaSettingsRow(coffee.crema.ui.CoreCopy.wakeMachineWithSaver.title, coffee.crema.ui.CoreCopy.wakeMachineWithSaver.sub) { CremaSwitch(wakeMachineWithSaver, vm::setWakeMachineWithSaver) }
        CremaSettingsRow("Keep screen on during brewing", "Holds the display awake while a shot, steam, hot water or a flush runs.", last = true) { CremaSwitch(keepScreenOnBrew, vm::setKeepScreenOnBrew) }
    }
    SettingsGroup("Guided brew cues") {
        val ui by vm.ui.collectAsStateWithLifecycle()
        CremaSettingsRow("Cue sound", "A short tone at step changes and before a pour target. Off by default — the step card always flashes.") {
            CremaSwitch(coffee.crema.ui.brewlog.BrewCueDefaults.soundOn(ui.brewCueSound), vm::setBrewCueSound)
        }
        CremaSettingsRow("Cue vibration", "A buzz at the same moments, where the device can vibrate.", last = true) {
            CremaSwitch(coffee.crema.ui.brewlog.BrewCueDefaults.hapticsOn(ui.brewCueHaptics), vm::setBrewCueHaptics)
        }
    }
    SettingsGroup("Units") {
        CremaSettingsRow("Temperature", "Units for every temperature readout.") {
            CremaSegmentedButton(
                options = listOf(SegOption("C", "°C"), SegOption("F", "°F")),
                value = tempUnit,
                onChange = vm::setTempUnit,
                groupWidth = 144.dp,
            )
        }
        CremaSettingsRow("Weight", "Units for dose and yield.") {
            CremaSegmentedButton(
                options = listOf(SegOption("g", "g"), SegOption("oz", "oz")),
                value = weightUnit,
                onChange = vm::setWeightUnit,
                groupWidth = 144.dp,
            )
        }
        CremaSettingsRow("Pressure", "Units for the pressure channel.") {
            CremaSegmentedButton(
                options = listOf(SegOption("bar", "bar"), SegOption("psi", "psi")),
                value = pressureUnit,
                onChange = vm::setPressureUnit,
                groupWidth = 144.dp,
            )
        }
        CremaSettingsRow("Volume", "Units for water and yield volume.") {
            CremaSegmentedButton(
                options = listOf(SegOption("ml", "ml"), SegOption("floz", "fl oz")),
                value = volumeUnit,
                onChange = vm::setVolumeUnit,
                groupWidth = 144.dp,
            )
        }
        CremaSettingsRow("Water tank", "How the Brew screen's tank readout reads.", last = true) {
            CremaSegmentedButton(
                options = listOf(SegOption("ml", "ml"), SegOption("percent", "%")),
                value = waterLevelUnit,
                onChange = vm::setWaterLevelUnit,
                groupWidth = 144.dp,
            )
        }
    }
}

@Composable
private fun SharingSection(
    vm: MainViewModel,
    ui: coffee.crema.ui.MainUiState,
    launchSave: (String, String?) -> Unit,
    launchSaveFile: (String, java.io.File?) -> Unit,
    launchRestore: (MainViewModel.RestoreMode) -> Unit,
    launchDe1appImport: () -> Unit,
    onResync: () -> Unit,
    onHomeAutomation: () -> Unit,
) {
    val vz = ui.visualizer
    val context = androidx.compose.ui.platform.LocalContext.current
    LaunchedEffect(Unit) { vm.visualizer.refreshAccount() }
    val openUrl: (String) -> Unit = { url ->
        context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(url)))
    }
    SettingsGroup("Visualizer") {
        when {
            !vz.configured -> {
                CremaSettingsRow("Account", "Visualizer isn't configured in this build (no client id).", last = true) {
                    CremaButton(onClick = { openUrl("https://visualizer.coffee") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Visit")
                }
            }
            vz.signedIn -> {
                CremaSettingsRow("Account", vz.account?.name ?: "Signed in") {
                    CremaButton(onClick = { vm.visualizer.signOut() }, variant = CremaButtonVariant.Outlined, label = "Sign out")
                }
                CremaSettingsRow("Test connection", "Round-trips your token against the API.", last = true) {
                    CremaButton(onClick = { vm.visualizer.testConnection() }, variant = CremaButtonVariant.Tonal, icon = "plugs-connected", enabled = !vz.busy, label = "Test")
                }
            }
            vz.needsReconnect -> {
                CremaSettingsRow("Sign-in ended", coffee.crema.visualizer.VISUALIZER_RECONNECT_LINE, last = true, stacked = true) {
                    androidx.compose.foundation.layout.Row(horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(8.dp)) {
                        CremaButton(onClick = { vm.visualizer.signOut(quiet = true) }, variant = CremaButtonVariant.Text, label = "Forget")
                        CremaButton(onClick = { vm.visualizer.beginSignIn(openUrl) }, variant = CremaButtonVariant.Filled, icon = "sign-in", enabled = !vz.busy, label = "Reconnect")
                    }
                }
            }
            else -> {
                CremaSettingsRow("Account", "Back up, share and compare shots on visualizer.coffee.", last = true) {
                    CremaButton(onClick = { vm.visualizer.beginSignIn(openUrl) }, variant = CremaButtonVariant.Filled, icon = "sign-in", enabled = !vz.busy, label = "Sign in")
                }
            }
        }
    }
    if (vz.signedIn) {
        SettingsGroup("Sync") {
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
                stacked = true,
            )
            CremaSettingsRow("Shots", "${ui.history.size} shot(s)" + (if (unsyncedCount > 0) " · $unsyncedCount unsynced" else "") + (if (noTelemetry > 0) " · $noTelemetry without telemetry" else "") + ". Last sync: $lastSyncLabel.", stacked = true) {
                CremaSegmentedButton(
                    options = listOf(SegOption("off", "Off"), SegOption("backup", "Push"), SegOption("pull", "Pull"), SegOption("two-way", "Both")),
                    value = vz.shotsDirection,
                    onChange = vm.visualizer::setShotsDirection,
                    fillWidth = true,
                )
            }
            CremaSettingsRow("Upload finished shots", "Push each shot to Visualizer as it finishes (needs a pushing direction).") {
                CremaSwitch(vz.autoUpload, vm::setVisualizerAutoUpload, enabled = vz.shotsDirection == "backup" || vz.shotsDirection == "two-way")
            }
            coffee.crema.ui.components.VisualizerAccountRows(vz, ui.sharing.visualizerUnsent, vm.visualizer::answerAccountChange)
            ui.sharing.catchUpOffer?.takeIf { it.destination == coffee.crema.ui.UploadTargetId.Visualizer }?.let { offer ->
                CatchUpRow(offer, busy = ui.sharing.catchUpBusy, onUpload = vm::runCatchUp, onDismiss = vm::dismissCatchUp)
            }
            CremaSettingsRow(
                "Sync now",
                vz.pullWaitingUntil?.let(::pullWaitingLine)
                    ?: ("Beans, roasters, then shots." + (if (unsyncedCount == 0) " All ${ui.history.size} local shots are on Visualizer." else " $unsyncedCount local shot(s) not uploaded yet.")),
            ) {
                CremaButton(
                    onClick = { vm.visualizer.syncNow() },
                    variant = CremaButtonVariant.Outlined,
                    icon = "arrows-clockwise",
                    enabled = (vz.shotsDirection != "off" || vz.beansDirection != "off" || vz.roastersDirection != "off") && !vz.busy && !vz.syncing,
                    label = if (vz.syncing) "Syncing…" else "Sync",
                )
            }
            CremaSettingsRow("Re-sync shots", "Re-pull everything from Visualizer, de-duplicated.", last = vz.premium != false) {
                CremaButton(onClick = onResync, variant = CremaButtonVariant.Outlined, icon = "clock-counter-clockwise", enabled = !vz.busy && !vz.syncing, label = "Re-sync")
            }
            if (vz.premium == false) {
                coffee.crema.ui.components.PremiumPushNotice(onUpgrade = { openUrl("https://visualizer.coffee/premium") })
            }
        }
        SettingsGroup("Upload options") {
            CremaSettingsRow("Default privacy", "Public = community feed; unlisted = link only; private = just you. Shots can override this in History.", stacked = true) {
                CremaSegmentedButton(
                    options = listOf(SegOption("public", "Public"), SegOption("unlisted", "Unlisted"), SegOption("private", "Private")),
                    value = vz.privacy,
                    onChange = vm.visualizer::setPrivacy,
                    fillWidth = true,
                )
            }
            CremaSettingsRow("Include profile", "Attach the full recipe (every segment) to uploads.") { CremaSwitch(vz.includeProfile, vm.visualizer::setIncludeProfile) }
            CremaSettingsRow("Include tasting notes", "Attach your journal text to uploads. Ratings always ride along.", last = true) { CremaSwitch(vz.includeNotes, vm.visualizer::setIncludeNotes) }
        }
    }
    if (vz.signedIn || ui.decent.linked || ui.sharing.syncLog.isNotEmpty()) {
        var showLog by remember { mutableStateOf(false) }
        SettingsGroup("Recent activity") {
            CremaSettingsRow(
                "Sync log",
                if (ui.sharing.syncLog.isEmpty()) "No sync activity yet." else "${ui.sharing.syncLog.size} recent event(s).",
                last = !showLog || ui.sharing.syncLog.isEmpty(),
            ) {
                CremaButton(onClick = { showLog = !showLog }, variant = CremaButtonVariant.Text, label = if (showLog) "Hide" else "Show", enabled = ui.sharing.syncLog.isNotEmpty())
            }
            if (showLog) {
                ui.sharing.syncLog.forEachIndexed { i, entry ->
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        PhIcon(
                            when (entry.direction) { "push" -> "cloud-arrow-up"; "pull" -> "cloud-arrow-down"; "delete" -> "trash"; else -> "cloud" },
                            sizeDp = 15,
                            tint = if (entry.error != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Column(Modifier.weight(1f)) {
                            Text(
                                "${entry.destination.displayName} · ${entry.entityLabel} · ${entry.name}",
                                style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis,
                            )
                            entry.error?.let {
                                Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                        }
                        Text(
                            coffee.crema.ui.relativeAgo(entry.at),
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    if (i != ui.sharing.syncLog.lastIndex) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                }
            }
        }
    }
    // Decent account (#84) — the owner's shot history on decentespresso.com.
    val dc = ui.decent
    SettingsGroup("Decent account") {
        if (dc.linked && !dc.needsReauth) {
            CremaSettingsRow("Account", decentAccountSummary(dc, ui.sharing.connectedSerial, ui.sharing.connectedSerialOnDecent)) {
                CremaButton(onClick = { vm.decent.signOut() }, variant = CremaButtonVariant.Outlined, label = "Sign out")
            }
            DecentUploadRows(
                dc = dc,
                offer = ui.sharing.catchUpOffer,
                busy = ui.sharing.catchUpBusy,
                onAutoUpload = vm::setDecentAutoUpload,
                onRunCatchUp = vm::runCatchUp,
                onDismissCatchUp = vm::dismissCatchUp,
            )
        } else {
            // Not linked, or the login stopped working: the form (prefilled when
            // signing in again), plus a way out for the stale account.
            CremaSettingsRow(
                "Account",
                decentAccountSummary(dc, ui.sharing.connectedSerial, ui.sharing.connectedSerialOnDecent),
                stacked = true,
                last = true,
            ) {
                Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    DecentSignInForm(dc = dc, onSignIn = { e, p -> vm.decent.signIn(e, p) })
                    if (dc.needsReauth) {
                        CremaButton(onClick = { vm.decent.signOut() }, variant = CremaButtonVariant.Text, label = "Sign out")
                    }
                }
            }
        }
    }
    SettingsGroup("Backup & restore") {
        CremaSettingsRow("Back up everything", "All custom profiles, beans, roasters, shots, settings and bag photos in one .crema.zip.") {
            coffee.crema.ui.screens.BackUpEverythingButton(vm, launchSaveFile)
        }
        CremaSettingsRow("Restore — merge", coffee.crema.ui.MERGE_RULE) {
            CremaButton(onClick = { launchRestore(MainViewModel.RestoreMode.MERGE) }, variant = CremaButtonVariant.Outlined, icon = "upload-simple", label = "Merge")
        }
        CremaSettingsRow("Restore — replace", "Wipe this device, then restore fully from a backup. Can't be undone.") {
            CremaButton(onClick = { launchRestore(MainViewModel.RestoreMode.WIPE) }, variant = CremaButtonVariant.Outlined, icon = "trash", label = "Replace")
        }
        coffee.crema.ui.screens.De1appImportRow(ui, launchDe1appImport)
    }
    val ds = ui.drive
    SettingsGroup("Google Drive") {
        if (ds.playAgain) {
            CremaSettingsRow("Use Google Play services again", coffee.crema.drive.DRIVE_PLAY_AGAIN_HINT) {
                CremaButton(onClick = { vm.drive.usePlayServicesAgain() }, variant = CremaButtonVariant.Outlined, enabled = !ds.busy, label = "Use again")
            }
        }
        if (!ds.connected && ds.needsReconnect) {
            CremaSettingsRow("Reconnect Google Drive", coffee.crema.drive.DRIVE_RECONNECT_LINE, last = !ds.browserInstead, stacked = true) {
                androidx.compose.foundation.layout.Row(horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(8.dp)) {
                    CremaButton(onClick = { vm.drive.disconnect(quiet = true) }, variant = CremaButtonVariant.Text, enabled = !ds.busy, label = "Forget")
                    CremaButton(onClick = { vm.drive.beginSignIn(openUrl) }, variant = CremaButtonVariant.Filled, icon = "cloud", enabled = ds.configured && !ds.busy, label = "Reconnect")
                }
            }
        } else if (!ds.connected) {
            CremaSettingsRow("Connect Google Drive", "Back up to and restore from your own Google Drive — only the files Crema creates.", last = !ds.browserInstead) {
                CremaButton(onClick = { vm.drive.beginSignIn(openUrl) }, variant = CremaButtonVariant.Filled, icon = "cloud", enabled = ds.configured && !ds.busy, label = "Connect")
            }
        }
        if (!ds.connected && ds.browserInstead) {
            CremaSettingsRow("Sign in with the browser instead", coffee.crema.drive.DRIVE_BROWSER_INSTEAD_HINT, last = true) {
                CremaButton(onClick = { vm.drive.signInWithBrowser(openUrl) }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", enabled = ds.configured && !ds.busy, label = "Browser")
            }
        }
        if (ds.connected) {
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
            CremaSettingsRow("Automatic Drive backup", listOfNotNull(ds.autoBackupPaused, "Upload a fresh backup when the app opens, daily or weekly.").joinToString(" ")) {
                CremaSwitch(ui.autoDriveBackup, vm::setAutoDriveBackup)
            }
            CremaSettingsRow("Disconnect", "Forget the Google Drive connection on this device.", last = true) {
                CremaButton(onClick = { vm.drive.disconnect() }, variant = CremaButtonVariant.Outlined, icon = "sign-out", enabled = !ds.busy, label = "Disconnect")
            }
        }
    }
    SettingsGroup("Storage and backups") {
        coffee.crema.ui.components.StorageBackupsRows(vm, ui, ui.drive)
    }
    SettingsGroup("Local export") {
        CremaSettingsRow("History export", "Your entire shot history as JSON — for spreadsheets and other tools.", last = true) {
            // Each shot is read whole first (#310 P4a), off the main thread.
            val exportScope = androidx.compose.runtime.rememberCoroutineScope()
            CremaButton(onClick = { exportScope.launch { launchSave("crema-history.crema.jsonl", vm.shotsJson(null)) } }, variant = CremaButtonVariant.Outlined, icon = "download-simple", label = "Export")
        }
    }
    SettingsGroup("Other integrations") {
        CremaSettingsRow("Home automation", "Publish the DE1 to your MQTT broker: Home Assistant, openHAB, Node-RED.", last = true) {
            CremaButton(onClick = onHomeAutomation, variant = CremaButtonVariant.Outlined, label = "Open")
        }
    }
}

@Composable
private fun CalibrationSection(
    vm: MainViewModel,
    ui: coffee.crema.ui.MainUiState,
    connected: Boolean,
    onApplyFlow: (Float) -> Unit,
) {
    val flowGate = ui.gate(Setting.FLOW_MULTIPLIER)
    SettingsGroup("Sensor calibration") {
        // Temperature and pressure calibration (#631), web's rows.
        coffee.crema.ui.components.CalibrationSensorRows(vm, ui, connected)
    }
    // Flow calibration (#674, spec §9.4): the switch, the Machine default
    // (staged draft + type-to-confirm), the machine's value, the profiles.
    val flowCalUi by vm.flowCal.ui.collectAsStateWithLifecycle()
    val flowView = flowCalUi.view
    val scaleConnected = ui.scaleState == coffee.crema.ble.ScaleBleManager.State.READY
    val mult = (if (flowView?.managed == true) flowView.machineDefault?.let { it.toInt() / 1000.0 } else null)
        ?: flowMultiplierValue(ui.de1MachineInfo) ?: 1.0
    var flowDraft by remember(mult) { mutableStateOf(mult) }
    val flowDirty = kotlin.math.abs(flowDraft - mult) > 0.0001
    val flowMax = (flowView?.cap?.toInt() ?: 2000) / 1000.0
    SettingsGroup("Flow calibration") {
        FlowCalMachineRows(
            flow = flowCalUi,
            connected = connected,
            scaleConnected = scaleConnected,
            gate = flowGate,
            onSwitch = vm.flowCal::setSwitch,
            remoteNote = "Change on ${ui.remoteHubLabel()}",
        ) {
            CremaSettingsRow("Machine default", "The multiplier for profiles without their own value.", needsConnection = !connected, gate = flowGate) {
                CremaStepper(value = flowDraft, unit = "×", step = 0.01, min = 0.35, max = flowMax, fmt = { fmt("%.2f", it) }, style = CremaStepperStyle.BareCompact, onChange = { flowDraft = it })
            }
            CremaSettingsRow("", null, gate = flowGate.copy(note = null)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    CremaButton(onClick = { onApplyFlow(flowDraft.toFloat()) }, variant = CremaButtonVariant.Filled, enabled = connected && flowDirty, label = "Apply")
                    CremaButton(onClick = { onApplyFlow(1.0f) }, variant = CremaButtonVariant.Outlined, enabled = connected && kotlin.math.abs(mult - 1.0) > 0.0001, label = "Reset to ×1.00")
                }
            }
        }
    }
    if (flowView?.machine == coffee.crema.core.FlowCalMachine.Ready) {
        SettingsGroup("Profiles") {
            FlowCalProfileRows(
                flow = flowCalUi,
                library = ui.profiles.map { it.id to it.name },
                nameOf = { id -> ui.profiles.firstOrNull { it.id == id }?.name ?: "a profile" },
                onOpen = vm.flowCal::open,
            )
        }
    }
}

@Composable
private fun AdvancedSection(
    vm: MainViewModel,
    ui: coffee.crema.ui.MainUiState,
    connected: Boolean,
    onNav: (String) -> Unit,
    onStageLineFreq: (String) -> Unit,
    onStageHeaterVoltage: (String) -> Unit,
    onResetPrefs: () -> Unit,
    onErase: () -> Unit,
) {
    SettingsGroup("Telemetry") {
        // The toggle reflects the user's OVERRIDE (auto/50/60), not the resolved
        // value — so it stays on "Auto" once the detector locks a frequency.
        val freqValue = when (ui.lineFreqOverride) {
            50.0f -> "50"
            60.0f -> "60"
            else -> "auto"
        }
        // On Auto, poll the resolved Hz (~1s; the DE1 locks ~1s into the first
        // shot) so the hint shows it live — mirrors the web's auto-detect hint.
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
        CremaSettingsRow("AC mains frequency", freqSub, needsConnection = !connected, stacked = true, gate = ui.gate(Setting.LINE_FREQUENCY)) {
            CremaSegmentedButton(
                options = listOf(SegOption("auto", "Auto"), SegOption("50", "50"), SegOption("60", "60")),
                value = freqValue,
                onChange = { if (it == "auto") vm.setLineFrequency(0.0f) else onStageLineFreq(it) },
                enabled = connected,
                fillWidth = true,
            )
        }
        // The core's trailing mean on the live chart, shared with web (X8, #630).
        CremaSettingsRow("Smooth pressure curve", "Filter chart noise on the live readout.", last = true) { CremaSwitch(ui.smoothPressure != false, vm::setSmoothPressure) }
    }
    // Outgoing webhooks (#661): shared; only the DE1 holder sends.
    SettingsGroup("Webhooks") { coffee.crema.ui.screens.WebhookSettingsRows(ui, vm, stacked = true) }
    SettingsGroup("Diagnostics") {
        CremaSettingsRow("Show debug / event-log panel", "Surfaces the raw BLE event log below.") {
            CremaSwitch(ui.showDebugPanel, vm::setShowDebugPanel)
        }
        if (ui.showDebugPanel) {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(
                    Modifier.fillMaxWidth()
                        .height(220.dp)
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
        coffee.crema.ui.screens.WaterTrialRows(ui, vm)
        coffee.crema.ui.components.SendLogsToDecentRow(vm, last = true)
    }
    SettingsGroup("Reconnects") { ReconnectTimelineList() }
    SettingsGroup("Multi-device") {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.padding(bottom = 6.dp),
        ) {
            CremaSettingsPill("Alpha")
            Text(
                "Experimental — still being validated on hardware.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        // Hub mode, applied live: this phone holds the machine and others
        // connect through it. Becoming a remote is "Connect through" in the
        // Devices sheet.
        HubModeRow(ui, device = "phone", onHubMode = vm::setHubMode)
        if (ui.multiDevice.proxyRole == "primary") {
            CremaSettingsRow("Replay capture as DE1", "Emulator only: replay the newest recorded shot as a fake DE1 instead of live Bluetooth. Restart to apply.") {
                CremaSwitch(ui.multiDevice.replayPrimary, vm::setReplayPrimary)
            }
        }
        // The manual hub address, in every role: it feeds the Devices sheet's
        // manual row on an emulator or a network without NSD.
        CremaSettingsRow("Hub host", "An IP, or 10.0.2.2 for an adb-forwarded emulator.") {
            CremaTextField(
                value = ui.multiDevice.proxyPrimaryHost,
                onValueChange = vm::setProxyPrimaryHost,
                placeholder = "10.0.2.2",
                singleLine = true,
                modifier = Modifier.width(160.dp),
            )
        }
        CremaSettingsRow("Hub port", "The relay port — see the hub's log line.", last = true) {
            CremaTextField(
                value = if (ui.multiDevice.proxyPrimaryPort > 0) ui.multiDevice.proxyPrimaryPort.toString() else "",
                onValueChange = { vm.setProxyPrimaryPort(it.filter(Char::isDigit).take(5).toIntOrNull() ?: 0) },
                placeholder = "8080",
                singleLine = true,
                modifier = Modifier.width(120.dp),
            )
        }
    }
    SettingsGroup("Paired devices") {
        // Relay v4 (spec §6.2, §6.4, §6.5), the same rows as the tablet's.
        RelayPairingRows(ui, vm.relayPairingActions(), stacked = true)
    }
    SettingsGroup("Service-grade") {
        // null until the connected DE1 reports its mains voltage (raw HeaterVoltage MMR).
        val hv = heaterVoltageValue(ui.de1MachineInfo)
        CremaSettingsRow("Mains heater voltage", "Wrong voltage damages the heater — service only.", last = true, needsConnection = !connected, stacked = true, gate = ui.gate(Setting.HEATER_VOLTAGE)) {
            CremaSegmentedButton(
                options = listOf(SegOption("120", "120 V"), SegOption("230", "230 V")),
                // No segment selected until the machine reports — matches the "—" in the
                // Machine readout above, rather than misleadingly defaulting to 230 V.
                value = hv ?: "",
                onChange = { if (it != hv) onStageHeaterVoltage(it) },
                enabled = connected,
                fillWidth = true,
            )
        }
    }
    SettingsGroup("Reset") {
        CremaSettingsRow(resetPreferencesTitle(ui), "Restore Crema's settings to defaults.") {
            CremaButton(onClick = onResetPrefs, variant = CremaButtonVariant.Text, label = "Reset")
        }
        CremaSettingsRow("Erase all data", "Delete every profile, bean and shot.", last = true) {
            CremaButton(onClick = onErase, variant = CremaButtonVariant.Text, danger = true, label = "Erase")
        }
    }
}

@Composable
private fun AboutSection(vm: MainViewModel, ui: coffee.crema.ui.MainUiState) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val openLink: (String) -> Unit = { url ->
        context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(url)))
    }
    SettingsGroup("Version") {
        val appVersion = remember {
            runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull() ?: "dev"
        }
        CremaSettingsRow("App") { CremaMonoReadout(appVersion, strong = true) }
        val coreVer = remember { runCatching { coffee.crema.core.coreVersion() }.getOrNull() ?: "—" }
        CremaSettingsRow("Core") { CremaMonoReadout("de1-core v$coreVer · UniFFI", strong = true) }
        CremaSettingsRow("Machine") { CremaMonoReadout("Decent DE1", strong = true) }
        // On-demand release check (issue #36) — tablet parity.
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
    SettingsGroup("Project") {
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
        CremaSettingsRow("Wikipedia", "Headlines on the screensaver, shortened. Text under CC BY-SA 4.0.", last = true) {
            CremaButton(onClick = { openLink("https://en.wikipedia.org/wiki/Portal:Current_events") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Visit")
        }
    }
    SettingsGroup("Open source libraries") {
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
    SettingsGroup("Legal") {
        // Shared with the web PWA, hosted at crema.maceiras.dev.
        CremaSettingsRow("Terms of Service", "License, hardware-risk disclaimer, limitation of liability.") {
            CremaButton(onClick = { openLink("https://crema.maceiras.dev/terms") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Read")
        }
        CremaSettingsRow("Privacy Policy", "Crema is local-only. No analytics, no tracking.", last = true) {
            CremaButton(onClick = { openLink("https://crema.maceiras.dev/privacy") }, variant = CremaButtonVariant.Outlined, icon = "arrow-square-out", label = "Read")
        }
    }
}

/* ───────────────────────── local primitives ────────────────────────────── */

@Composable
private fun HeroKV(key: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(key, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        CremaMonoReadout(value, strong = true)
    }
}

// Maintenance burn-down row (proto .pst-burn).
@Composable
private fun PMaintRow(
    title: String,
    note: String,
    value: String,
    pct: Float,
    due: Boolean,
    onMarkDone: () -> Unit,
    last: Boolean = false,
) {
    val amber = Color(0xFFDBA764)
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.bodyLarge)
                Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Text(
                if (due) "$value · due" else value,
                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.sp, fontFeatureSettings = "tnum"),
                color = if (due) amber else MaterialTheme.colorScheme.onSurface,
            )
        }
        Box(
            Modifier.fillMaxWidth().height(7.dp).clip(RoundedCornerShape(999.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerHighest),
        ) {
            Box(
                Modifier.fillMaxWidth(pct.coerceIn(0f, 1f)).fillMaxHeight()
                    .clip(RoundedCornerShape(999.dp))
                    .background(if (due) amber else MaterialTheme.colorScheme.primary),
            )
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            CremaButton(onClick = onMarkDone, variant = CremaButtonVariant.Text, label = "Mark done")
        }
    }
    if (!last) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
}
