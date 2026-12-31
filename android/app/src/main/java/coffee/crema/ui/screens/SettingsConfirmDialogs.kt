package coffee.crema.ui.screens

import coffee.crema.ui.fmt
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.drive.DriveBackupRow
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaConfirmDialog
import coffee.crema.core.ConfirmAction
import coffee.crema.core.ConfirmQuestion
import coffee.crema.ui.confirmText
import coffee.crema.core.ConfirmLevel
import coffee.crema.ui.components.DriveBackupPicker
import coffee.crema.ui.components.backupDate
import kotlinx.coroutines.launch

/**
 * The staged destructive-action confirm state, shared by the tablet
 * `SettingsScreen` and the phone `PhoneSettingsScreen` (issue 27) — both had it
 * copied verbatim. Each `pending*`/`confirm*` flag is its own `rememberSaveable`
 * (survives rotation / process death, as before); the rows in either shell flip
 * them (`state.confirmErase = true`, `state.pendingCycle = "descale"`, …) and
 * [SettingsConfirmDialogs] renders the matching dialog.
 *
 * [launchSave] is the SAF export-to-file plumbing (CreateDocument launcher +
 * the deferred text payload) — plain `remember`, not saveable, since a multi-MB
 * history JSON would blow the 1 MB Binder cap on background.
 */
@androidx.compose.runtime.Stable
class SettingsConfirmState(
    resetPrefs: MutableState<Boolean>,
    erase: MutableState<Boolean>,
    heaterVoltage: MutableState<String?>,
    lineFreq: MutableState<String?>,
    flowMultiplier: MutableState<Float?>,
    cycle: MutableState<String?>,
    resync: MutableState<Boolean>,
    val launchSave: (name: String, content: String?) -> Unit,
    /** Binary SAF export — the `.crema.zip` backup (bean photos ride along), a temporary file. */
    val launchSaveFile: (name: String, file: java.io.File?) -> Unit,
    val launchRestore: (mode: MainViewModel.RestoreMode) -> Unit,
    /** Pick a de1app `settings.tdb` to import (#656). */
    val launchDe1appImport: () -> Unit,
) {
    var confirmResetPrefs by resetPrefs
    var confirmErase by erase
    var pendingHeaterVoltage by heaterVoltage
    var pendingLineFreq by lineFreq
    var pendingFlowMultiplier by flowMultiplier
    var pendingCycle by cycle
    var pendingResync by resync
}

/** Build the shared confirm-state holder (saveable flags + SAF export launcher). */
@Composable
fun rememberSettingsConfirmState(vm: MainViewModel): SettingsConfirmState {
    val resetPrefs = rememberSaveable { mutableStateOf(false) }
    val erase = rememberSaveable { mutableStateOf(false) }
    val heaterVoltage = rememberSaveable { mutableStateOf<String?>(null) }
    val lineFreq = rememberSaveable { mutableStateOf<String?>(null) }
    val flowMultiplier = rememberSaveable { mutableStateOf<Float?>(null) }
    val cycle = rememberSaveable { mutableStateOf<String?>(null) }
    val resync = rememberSaveable { mutableStateOf(false) }
    // SAF export-to-file plumbing (same pattern as History / Beans / Profiles).
    val pendingExport = remember { mutableStateOf<String?>(null) }
    // octet-stream keeps the suggested `.crema.jsonl` name as given: with
    // "application/json" the storage provider appends ".json".
    val saveLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val t = pendingExport.value; pendingExport.value = null
        if (uri != null && t != null) vm.writeTextToUri(uri, t)
    }
    // Binary SAF export — the `.crema.zip` backup, a temporary file in the
    // cache (#310 P2a). Held in plain `remember`; a dismissed picker removes it.
    val pendingExportFile = remember { mutableStateOf<java.io.File?>(null) }
    val saveFileLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        val f = pendingExportFile.value; pendingExportFile.value = null
        if (f != null) { if (uri != null) vm.writeFileToUri(uri, f) else vm.releaseBackupFile(f) }
    }
    // SAF restore-from-file plumbing. The VM plans the picked file and shows
    // the report, which gates a Replace behind the typed confirm, with numbers.
    val pendingRestoreMode = remember { mutableStateOf(MainViewModel.RestoreMode.MERGE) }
    val openLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) vm.restoreBackup(uri, pendingRestoreMode.value)
    }
    // Import de1app settings (#656): the VM plans the picked file and shows it.
    val de1appLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) vm.reviewDe1appImport(uri)
    }
    return remember(vm) {
        SettingsConfirmState(
            resetPrefs, erase, heaterVoltage, lineFreq, flowMultiplier, cycle, resync,
            launchSave = { name, content ->
                if (content != null) { pendingExport.value = content; saveLauncher.launch(name) }
            },
            launchSaveFile = { name, file ->
                if (file != null) { pendingExportFile.value = file; saveFileLauncher.launch(name) }
            },
            launchRestore = { mode ->
                pendingRestoreMode.value = mode
                openLauncher.launch(arrayOf("application/json", "application/octet-stream", "*/*"))
            },
            // A .tdb has no registered type: providers offer it as octet-stream or plain text.
            launchDe1appImport = { de1appLauncher.launch(arrayOf("application/octet-stream", "text/plain", "*/*")) },
        )
    }
}

/**
 * Renders the seven staged confirm dialogs (reset-prefs, erase-all, heater
 * voltage, AC mains frequency, flow calibration, maintenance cycle, Visualizer
 * re-pull) for whichever of [state]'s flags is set. Identical bodies across both
 * settings shells — title/body/typed-confirm copy and the VM writes live here.
 */
@Composable
fun SettingsConfirmDialogs(state: SettingsConfirmState, vm: MainViewModel, ui: MainUiState) {
    if (state.confirmResetPrefs) {
        val text = confirmText(ConfirmQuestion.ResetPreferences)
        CremaConfirmDialog(
            title = text.title,
            body = text.body,
            confirmLabel = text.confirmLabel,
            action = ConfirmAction.ResetPreferences,
            onConfirm = { vm.resetPreferences(); state.confirmResetPrefs = false },
            onDismiss = { state.confirmResetPrefs = false },
        )
    }
    if (state.confirmErase) {
        val text = confirmText(ConfirmQuestion.EraseAll)
        CremaConfirmDialog(
            title = text.title,
            body = text.body,
            confirmLabel = text.confirmLabel,
            action = ConfirmAction.EraseAll,
            onConfirm = { vm.eraseAll(); state.confirmErase = false },
            onDismiss = { state.confirmErase = false },
        )
    }
    // Heater voltage is service-grade and HARDWARE-DAMAGING if mis-set: the
    // web's MainsConfirmModal makes the user literally type the voltage, so the
    // dialog here requires the same typed value before Confirm arms.
    // The staged value is one of the row's choices ("120", "230"), so always a number.
    state.pendingHeaterVoltage?.toUShortOrNull()?.let { volts ->
        val text = confirmText(ConfirmQuestion.SetMainsVoltage(volts))
        CremaConfirmDialog(
            title = text.title,
            body = text.body,
            confirmLabel = text.confirmLabel,
            action = ConfirmAction.SetMainsVoltage(volts),
            onConfirm = {
                vm.setHeaterVoltage(volts.toInt())
                state.pendingHeaterVoltage = null
            },
            onDismiss = { state.pendingHeaterVoltage = null },
        )
    }
    // AC mains frequency — same type-to-confirm treatment (web MainsConfirmModal
    // kind="hz"): no hardware damage, but the volume integrator drifts ~5 % when
    // mis-set: typed back like the voltage, but not shown as destructive (#602).
    // The staged value is one of the row's choices ("50", "60"), so always a number.
    state.pendingLineFreq?.toUShortOrNull()?.let { hz ->
        val text = confirmText(ConfirmQuestion.SetMainsFrequency(hz))
        CremaConfirmDialog(
            title = text.title,
            body = text.body,
            confirmLabel = text.confirmLabel,
            action = ConfirmAction.SetMainsFrequency(hz),
            onConfirm = {
                vm.setLineFrequency(hz.toFloat())
                state.pendingLineFreq = null
            },
            onDismiss = { state.pendingLineFreq = null },
        )
    }
    // Flow-calibration write — web gates Apply/Reset behind typing "flow".
    state.pendingFlowMultiplier?.let { mult ->
        // #674: a profile with its own value doesn't move with the default.
        val flowCal by vm.flowCal.ui.collectAsStateWithLifecycle()
        val ownValue = flowCal.view?.let { v ->
            v.profiles.firstOrNull { it.profileId == v.activeProfileId }
                ?.takeIf { v.managed && (it.mode == coffee.crema.core.FlowCalMode.Fixed || it.mode == coffee.crema.core.FlowCalMode.Auto) }
        }
        val ownNote = ownValue?.let { p ->
            val name = vm.ui.value.profiles.firstOrNull { it.id == p.profileId }?.name ?: "The active profile"
            " $name uses its own value (${coffee.crema.ui.FlowCalText.times(p.value)}). This applies to profiles without one."
        } ?: ""
        val text = confirmText(ConfirmQuestion.SetFlowDefault(fmt("%.2f", mult)))
        CremaConfirmDialog(
            title = text.title,
            body = text.body + ownNote,
            confirmLabel = text.confirmLabel,
            // A deliberate input, not a destructive one: no danger styling, any case (as web).
            action = ConfirmAction.SetFlowDefault,
            onConfirm = {
                vm.setFlowMultiplier(mult)
                state.pendingFlowMultiplier = null
            },
            onDismiss = { state.pendingFlowMultiplier = null },
        )
    }
    // Maintenance cycles take minutes and need the kit fitted — confirm first
    // (web WaterSection's cycle ConfirmDialog).
    state.pendingCycle?.let { cycle ->
        val text = coffee.crema.ui.maintenanceText(cycle, ui.descaleBoiler, fahrenheit = ui.tempUnit == "F")
        CremaConfirmDialog(
            title = text.title,
            body = text.body,
            confirmLabel = text.confirmLabel,
            action = ConfirmAction.StartMaintenance,
            onConfirm = {
                when (cycle) {
                    "descale" -> vm.startDescale()
                    "clean" -> vm.startClean()
                    else -> vm.startSteamRinse()
                }
                state.pendingCycle = null
            },
            onDismiss = { state.pendingCycle = null },
        )
    }
    if (state.pendingResync) CremaConfirmDialog(
        title = "Re-pull every shot?",
        body = "Re-pulls your entire Visualizer history from the beginning. Existing shots are de-duplicated against what you already have.",
        confirmLabel = "Re-pull",
        onConfirm = { vm.visualizer.resyncAllShots(); state.pendingResync = false },
        onDismiss = { state.pendingResync = false },
    )
    // Import de1app settings (#656): the core's plan, saved only on confirm.
    ui.de1appImport?.let { review ->
        CremaConfirmDialog(
            title = review.title,
            body = review.body,
            confirmLabel = review.confirmLabel,
            onConfirm = vm::confirmDe1appImport,
            onDismiss = vm::dismissDe1appImport,
        )
    }
    // The Drive picker: choose a backup, then Merge, or Replace behind the same
    // type-to-confirm as a file.
    val driveState by vm.drive.state.collectAsStateWithLifecycle()
    driveState.backups?.let { rows ->
        DriveBackupPicker(
            rows = rows,
            onMerge = { vm.drive.restoreBackup(it.id, wipe = false) },
            onReplace = { vm.drive.restoreBackup(it.id, wipe = true) },
            onDismiss = vm.drive::closeBackupPicker,
        )
    }
    // A restore that didn't finish: run it again, or Dismiss, which lets its
    // deletes run under the same checks.
    ui.interruptedRestore?.let { name ->
        CremaConfirmDialog(
            title = "Your last restore didn't finish",
            body = "Your last restore from $name didn't finish. Run it again to complete it, or dismiss this if you don't have that backup any more.",
            confirmLabel = "Dismiss",
            cancelLabel = "Later",
            onConfirm = vm::dismissInterruptedRestore,
            onDismiss = vm::laterInterruptedRestore,
        )
    }
    // A restored backup's webhook settings (#661): never applied without an OK,
    // as a backup can come from someone else. Shows the host the URL sends to.
    val webhookHold by vm.restoreWebhookHold.collectAsStateWithLifecycle()
    webhookHold?.let { held ->
        CremaConfirmDialog(
            title = "Apply the webhook from this backup?",
            body = coffee.crema.ui.heldWebhookMessage(held, ui.webhooks),
            confirmLabel = "Apply",
            cancelLabel = "Keep mine",
            onConfirm = vm::applyRestoreWebhook,
            onDismiss = vm::keepRestoreWebhook,
        )
    }
    // The restore report: what a picked backup will do, before it does it.
    // Its gate is the plan's (#608): Replace asks for the core's typed word; a
    // Merge with shots deleted here can bring them back, which shows its own
    // numbers first. Replace offers a backup first: to Drive when it's
    // connected, else a file through the save picker.
    ui.restoreReport?.let { report ->
        val wipes = report.confirm is ConfirmLevel.Typed
        // A wipe waits for every backup, its own Back up first and any other (#608 review).
        val backupRunning = report.backingUp || ui.backupProgress.isNotEmpty() || ui.drive.busy
        val toDrive = ui.drive.connected
        // X44: Back up first is a choice inside this one dialog, on by default.
        var backUpFirst by rememberSaveable { mutableStateOf(true) }
        val backUp = wipes && report.offerBackUpFirst && backUpFirst
        CremaConfirmDialog(
            title = report.title,
            body = report.message,
            confirmLabel = when {
                report.backingUp -> "Backing up…"
                backUp -> "Back up, then replace"
                wipes -> "Replace everything"
                else -> "Restore"
            },
            action = if (wipes) ConfirmAction.RestoreReplace else ConfirmAction.RestoreMerge,
            armed = !(wipes && backupRunning),
            onConfirm = { if (backUp) vm.restoreBackUpThenReplace(toDrive) else vm.confirmRestore() },
            onDismiss = vm::dismissRestore,
            extra = if (report.bringBack > 0 || (wipes && report.offerBackUpFirst)) {
                {
                    if (!wipes && report.bringBack > 0) {
                        coffee.crema.ui.components.ConfirmCheckbox(
                            checked = report.reviving,
                            label = "Also bring back ${coffee.crema.ui.plural(report.bringBack, "shot")} deleted on this device",
                            onChange = { if (it) vm.restoreBringBack() else vm.restoreKeepDeleted() },
                        )
                    }
                    if (wipes && report.offerBackUpFirst) {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Back up first", style = MaterialTheme.typography.labelMedium)
                            coffee.crema.ui.components.CremaSegmentedButton(
                                options = listOf(
                                    coffee.crema.ui.components.SegOption(
                                        "yes",
                                        coffee.crema.restore.backUpFirstLabel(
                                            if (toDrive) coffee.crema.core.BackupDestination.Drive else coffee.crema.core.BackupDestination.File,
                                        ),
                                    ),
                                    coffee.crema.ui.components.SegOption("no", "Don’t back up"),
                                ),
                                value = if (backUpFirst) "yes" else "no",
                                onChange = { backUpFirst = it == "yes" },
                                fillWidth = true,
                            )
                        }
                    }
                }
            } else {
                null
            },
        )
    }
}

/**
 * "Back up" — builds the `.crema.zip` into a temporary file (off the main
 * thread, see [MainViewModel.buildBackupZipFile]) and hands it to the SAF save
 * picker. While it builds, it shows how far it is and offers Cancel, so a
 * double tap can't queue a second walk. Shared by the tablet and phone
 * Settings screens.
 */
@Composable
fun BackUpEverythingButton(
    vm: MainViewModel,
    launchSaveFile: (name: String, file: java.io.File?) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var building by remember { mutableStateOf(false) }
    val ui by vm.ui.collectAsStateWithLifecycle()
    val progress = ui.backupProgress[coffee.crema.ui.BackupKind.FILE]
    if (building) {
        CremaButton(
            onClick = { vm.cancelBackup(coffee.crema.ui.BackupKind.FILE) },
            variant = CremaButtonVariant.Outlined,
            icon = "x",
            label = progress?.let { "Cancel · ${it.shotsWritten} of ${it.shotsTotal}" } ?: "Cancel",
        )
        return
    }
    CremaButton(
        onClick = {
            building = true
            scope.launch {
                try {
                    launchSaveFile(vm.backupFileName(), vm.buildBackupZipFile())
                } finally {
                    building = false
                }
            }
        },
        variant = CremaButtonVariant.Filled,
        icon = "download-simple",
        label = "Back up",
    )
}

/**
 * "Import de1app settings" (#656), the last row of Backup & restore on the
 * tablet and phone Settings: pick a de1app `settings.tdb`, see every change,
 * confirm. Only the device holding the DE1 imports, so a remote's row is
 * gated.
 */
@Composable
fun De1appImportRow(ui: MainUiState, launch: () -> Unit) {
    val gate = if (ui.mirror == null) {
        coffee.crema.ui.components.RowGate.Open
    } else {
        coffee.crema.ui.components.RowGate(editable = false, note = coffee.crema.settings.DE1APP_IMPORT_REMOTE_NOTE)
    }
    coffee.crema.ui.components.CremaSettingsRow(
        "Import de1app settings",
        "Bring the schedule, sleep, charging, dose, steam, hot water and flush settings over from a de1app settings.tdb. You see every change before it is saved.",
        last = true,
        gate = gate,
    ) {
        CremaButton(onClick = launch, variant = CremaButtonVariant.Outlined, icon = "upload-simple", enabled = gate.editable, label = "Import")
    }
}
