package coffee.crema.ui

import coffee.crema.core.MmrRegister
import coffee.crema.machine.MachineCommand
import kotlin.math.roundToInt
import coffee.crema.machine.QcField
import coffee.crema.settings.ConfigSnapshot
import coffee.crema.settings.MirroredSettings
import coffee.crema.settings.carries

/*
 * The effective projection (spec §7.2): what the screens show. On a normal
 * device or a hub it is the device's own state, unchanged. On a remote the
 * mirror slice is laid over the own values for the machine and session
 * settings (groups A and B), in order: the hub's last snapshot, then edits
 * still awaiting the hub's answer, then the hub's custom profile. Personal
 * settings (group C) are never overlaid. Nothing here is persisted: the VM
 * persists from its own state.
 */

/** This state as the screens show it. The identity while [MainUiState.mirror]
 *  is null; memoised on the source instance otherwise. */
fun MainUiState.effective(): MainUiState {
    val m = mirror ?: return this
    EffectiveMemo.last?.let { (source, projected) -> if (source === this) return projected }
    val projected = project(m)
    EffectiveMemo.last = this to projected
    return projected
}

/** The last projection, by source identity (one entry is enough: the UI
 *  pipeline and the VM project the same latest state). */
private object EffectiveMemo {
    @Volatile var last: Pair<MainUiState, MainUiState>? = null
}

private fun MainUiState.project(m: MirroredSettings): MainUiState {
    var s = this
    m.snapshot?.let { s = s.withSnapshot(it, m) }
    for (edit in m.pending.values.sortedBy { it.generation }) s = edit.command.applyTo(s)
    // A paired remote brews no recipe of its own (O1): the picked one waits
    // in this device's settings until it is unpaired. A brew begun before
    // pairing keeps its page until it ends.
    if (!guidedBrewHolds()) s = s.copy(brewLibrary = s.brewLibrary.copy(activeRecipeId = null))
    return s
}

/** The hub's known values from [cfg]. Units are personal now (C) and stay
 *  this device's own. A profile id this device can't show keeps its own. */
private fun MainUiState.withSnapshot(cfg: ConfigSnapshot, m: MirroredSettings): MainUiState {
    val overlay = m.profileOverlay
    val profileId = cfg.activeProfileId?.takeIf { id -> overlay?.id == id || profiles.any { it.id == id } } ?: activeProfileId
    val brew = cfg.cup?.changes?.takeUnless { it.isEmpty }
    return copy(
        activeProfileId = profileId,
        mirroredProfile = overlay,
        mirroredProfileJson = m.profileJson,
        mirroredBeanSummary = m.beanSummary,
        mirroredBagEmpty = cfg.activeBagEmpty,
        brewParams = brew,
        doseFollow = m.doseFollow,
        milkProbe = m.milkProbe,
        // The hub's steam from milk weight (#848): never this device's own.
        steamMilk = SteamMilkUi(view = cfg.steamMilk?.view?.let { v -> v.copy(step = v.step?.let { m.steamStep?.over(it) ?: it }) }, appliedAtWallMs = cfg.steamMilk?.appliedAtWallMs, hubJug = cfg.steamMilk?.jug),
        activeBeanId = cfg.activeBeanId,
        mirroredBag = mirroredBagOf(cfg),
        mirroredBagRoaster = cfg.activeBagRoaster,
        activeGrinderId = cfg.activeGrinderId,
        mirroredGrinder = cfg.activeGrinderId?.takeIf { it.isNotEmpty() }?.let { id ->
            coffee.crema.core.Grinder(
                id = id,
                name = cfg.activeGrinderName.orEmpty(),
                scale = cfg.activeGrinderScale ?: coffee.crema.beans.DEFAULT_GRIND_SCALE,
                updatedAt = 0L,
            )
        },
        // The hub's own resolved target, for the readout and chips.
        hotWaterTarget = cfg.hotWaterTarget,
        // The hub's time to ready (#671): a remote's own core never runs it.
        timeToReady = m.timeToReady,
        timeToReadyFromWallMs = m.timeToReadyFromWallMs,
        qcGrind = cfg.qcGrind,
        // The hub's machine registers (A12, A13, A15) and its line frequency (A14).
        de1Device = de1Device.copy(
            de1MachineInfo = de1MachineInfo + listOfNotNull(
                cfg.heaterVoltage?.let { MmrRegister.HeaterVoltage to it.toUInt() },
                cfg.flowMultiplier?.let { MmrRegister.CalibrationFlowMultiplier to (it * 1000f).roundToInt().toUInt() },
                cfg.cupWarmerTempC?.let { MmrRegister.CupWarmerTemp to it.toUInt() },
            ),
            lineFreqHz = cfg.lineFrequencyHz ?: lineFreqHz,
        ),
        lineFreqOverride = cfg.lineFrequencyOverride,
        machineSettings = machineSettings.copy(
            stopOnWeight = cfg.stopOnWeight,
            autoTare = cfg.autoTare,
            maxShotDurationS = cfg.maxShotDurationS,
            qcSteamTimeS = cfg.qcSteamTimeS,
            qcSteamFlowMlS = cfg.qcSteamFlowMlS,
            qcSteamTempC = cfg.qcSteamTempC,
            qcHotWaterTempC = cfg.qcHotWaterTempC,
            qcHotWaterVolumeMl = cfg.qcHotWaterVolumeMl,
            // The hub's dose where its snapshot carries it (unknown rows show "—").
            qcHotWaterMode = cfg.qcHotWaterMode ?: qcHotWaterMode,
            qcHotWaterTimeS = cfg.qcHotWaterTimeS ?: qcHotWaterTimeS,
            qcHotWaterTimeNoLimit = cfg.qcHotWaterTimeNoLimit ?: qcHotWaterTimeNoLimit,
            qcHotWaterRatio = cfg.qcHotWaterRatio ?: qcHotWaterRatio,
            qcFlushTimeS = cfg.qcFlushTimeS,
            qcFlushTempC = cfg.qcFlushTempC,
            steamEco = cfg.steamEco,
            steamTwoTap = cfg.steamTwoTap,
            fanThresholdC = cfg.fanThresholdC,
            waterRefillPointMm = cfg.waterRefillPointMm,
            volumeStopWithScale = cfg.volumeStopWithScale,
            requireScale = cfg.requireScale,
            preFlush = cfg.preFlush,
            steamPurge = cfg.steamPurge,
            idleSleepMin = cfg.idleSleepMin,
            // The hub's schedule (#678), shown read-only; unknown stays this
            // device's own value behind the "Waiting for" gate.
            machineSchedule = cfg.machineSchedule ?: machineSchedule,
        ),
    )
}

/**
 * The hub's active bag as far as Brew's grind needs it (#488 S8): its id and
 * name, and only the hub's saved grind for the hub's grinder, so a remote's
 * unsaved-grind marker and Save compare against the hub's bag, never this
 * device's own copy. Null with no bag on the hub.
 */
private fun MainUiState.mirroredBagOf(cfg: ConfigSnapshot): coffee.crema.core.Bean? {
    val id = cfg.activeBeanId?.takeIf { it.isNotEmpty() } ?: return null
    val name = cfg.activeBagName ?: beans.firstOrNull { it.id == id }?.name.orEmpty()
    return coffee.crema.core.Bean(
        id = id,
        name = name,
        grinds = listOfNotNull(cfg.activeBagGrind),
        metadata = kotlinx.serialization.json.JsonObject(emptyMap()),
        createdAt = 0L,
        updatedAt = 0L,
    )
}

/** [id] as the active profile. A profile change clears the Quick-Controls
 *  override: it was dialled against the old profile (Decenza clears its
 *  temperature override on a profile load). Every path that changes the active
 *  profile goes through here. */
fun MainUiState.withActiveProfileId(id: String?): MainUiState = copy(activeProfileId = id, brewParams = null, profileCleared = id == null)

/** What a config command shows, without its side effects: the #203
 *  `showConfig` body as a pure function. */
fun MachineCommand.Config.applyTo(s: MainUiState): MainUiState = when (this) {
    // Switching profiles clears any Quick-Controls override, and the hub's
    // custom profile no longer applies.
    is MachineCommand.SetActiveProfile ->
        s.withActiveProfileId(id).copy(mirroredProfile = null, mirroredProfileJson = null)
    is MachineCommand.SetActiveBean -> s.copy(activeBeanId = id)
    // A remote's pending pick shows its own record until the hub's snapshot comes.
    is MachineCommand.SetActiveGrinder -> s.copy(activeGrinderId = id, mirroredGrinder = null)
    // As text, as sent (#488 round 2).
    // The text its refusal checked: trimmed (REVIEW-526).
    is MachineCommand.SetGrind -> s.copy(qcGrind = grind.trim())
    is MachineCommand.SetStopOnWeight -> s.copy(machineSettings = s.machineSettings.copy(stopOnWeight = on))
    is MachineCommand.SetAutoTare -> s.copy(machineSettings = s.machineSettings.copy(autoTare = on))
    is MachineCommand.SetQc -> when (field) {
        QcField.STEAM_TIME -> s.copy(machineSettings = s.machineSettings.copy(qcSteamTimeS = value))
        QcField.STEAM_FLOW -> s.copy(machineSettings = s.machineSettings.copy(qcSteamFlowMlS = value))
        QcField.STEAM_TEMP -> s.copy(machineSettings = s.machineSettings.copy(qcSteamTempC = value))
        QcField.HOT_WATER_TEMP -> s.copy(machineSettings = s.machineSettings.copy(qcHotWaterTempC = value))
        // An older remote's volume verb: the hub sets the volume and switches
        // to volume mode, so the edit has a visible effect (spec §4).
        QcField.HOT_WATER_VOLUME -> s.copy(machineSettings = s.machineSettings.copy(qcHotWaterVolumeMl = value, qcHotWaterMode = coffee.crema.core.HotWaterMode.Volume))
        QcField.FLUSH_TIME -> s.copy(machineSettings = s.machineSettings.copy(qcFlushTimeS = value))
        QcField.FLUSH_TEMP -> s.copy(machineSettings = s.machineSettings.copy(qcFlushTempC = value))
    }
    // A remote's edit, laid over the hub's cup until the hub's snapshot shows it.
    is MachineCommand.AdjustCup -> s.copy(brewParams = (s.brewParams ?: coffee.crema.core.CupChanges()).with(changes))
    is MachineCommand.ResetCup -> s.copy(brewParams = field?.let { s.brewParams?.without(it) })
}

/** A remote is waiting for its hub's first snapshot: derived readouts (mode
 *  targets, stop targets, the brew targets) show "—", not this device's own
 *  values as the hub's (spec §7.2, "Unknown keys"). */
val MainUiState.awaitingHubValues: Boolean get() = mirror != null && mirror.snapshot == null

/**
 * Whether this remote knows the hub's value of [setting]. Personal settings
 * are always this device's own; a snapshot setting is known once a snapshot
 * carries it; a setting no snapshot carries (the scale's) is not known here.
 * On a normal device or a hub, everything is known.
 */
fun MainUiState.knownOnRemote(setting: coffee.crema.settings.Setting): Boolean {
    val m = mirror ?: return true
    return when (setting.mirroredVia) {
        coffee.crema.settings.MirrorSource.NONE -> true
        coffee.crema.settings.MirrorSource.SNAPSHOT -> m.snapshot?.carries(setting) ?: false
        coffee.crema.settings.MirrorSource.SCALE_ECHO -> setting in scaleEchoed
        coffee.crema.settings.MirrorSource.NONE_AVAILABLE -> false
    }
}

/** How a setting's row behaves on this device (spec §7.6). */
enum class SettingAvailability { EDITABLE, VIA_HUB, PENDING, UNCONFIRMED, READ_ONLY, VIEW_ONLY, UNKNOWN, OFFLINE }

/**
 * The one function every settings row and Quick Controls row asks (§7.6):
 * on a normal device or a hub, and for personal settings, EDITABLE. On a
 * remote, a value it doesn't know is UNKNOWN; a relayed setting is VIA_HUB
 * (PENDING while an edit awaits the hub, UNCONFIRMED when the hub never
 * answered, OFFLINE while the link redials, VIEW_ONLY on a view-only
 * remote); every other machine or session setting is READ_ONLY.
 */
fun MainUiState.availability(setting: coffee.crema.settings.Setting): SettingAvailability {
    val m = mirror ?: return SettingAvailability.EDITABLE
    if (setting.group == coffee.crema.settings.SettingGroup.C_PERSONAL) return SettingAvailability.EDITABLE
    if (!knownOnRemote(setting)) return SettingAvailability.UNKNOWN
    return when (setting.onRemote) {
        coffee.crema.settings.OnRemote.RELAYED -> when {
            multiDevice.mirrorViewOnly -> SettingAvailability.VIEW_ONLY
            m.reconnecting || multiDevice.mirrorReconnecting -> SettingAvailability.OFFLINE
            setting in m.unconfirmed -> SettingAvailability.UNCONFIRMED
            setting in m.pending -> SettingAvailability.PENDING
            else -> SettingAvailability.VIA_HUB
        }
        coffee.crema.settings.OnRemote.READ_ONLY -> SettingAvailability.READ_ONLY
        coffee.crema.settings.OnRemote.LOCAL -> SettingAvailability.EDITABLE
    }
}

/** Whether the row's control takes input. */
val SettingAvailability.editable: Boolean
    get() = this == SettingAvailability.EDITABLE || this == SettingAvailability.VIA_HUB ||
        this == SettingAvailability.PENDING || this == SettingAvailability.UNCONFIRMED

/** The line a row shows under its title on a remote, or null. */
fun MainUiState.availabilityNote(setting: coffee.crema.settings.Setting): String? {
    val hub = remoteHubLabel()
    return when (availability(setting)) {
        SettingAvailability.EDITABLE, SettingAvailability.VIA_HUB -> null
        SettingAvailability.PENDING -> "Sending to $hub…"
        SettingAvailability.UNCONFIRMED -> "$hub didn’t answer — this may not have been applied"
        SettingAvailability.READ_ONLY -> "Change on $hub"
        SettingAvailability.VIEW_ONLY -> coffee.crema.machine.RelayMachine.viewOnly(hub)
        SettingAvailability.OFFLINE -> "Reconnecting to $hub…"
        SettingAvailability.UNKNOWN -> when {
            setting.mirroredVia == coffee.crema.settings.MirrorSource.NONE_AVAILABLE -> "Change on $hub"
            else -> "Waiting for $hub"
        }
    }
}

/** [this] plus the scale settings a weight-stream sample reported; the same
 *  set when nothing new was reported (the stream runs at several Hz). */
internal fun Set<coffee.crema.settings.Setting>.withEchoes(volume: Boolean, standby: Boolean, smoothing: Boolean, autoStop: Boolean): Set<coffee.crema.settings.Setting> {
    val reported = listOfNotNull(
        coffee.crema.settings.Setting.SCALE_VOLUME.takeIf { volume },
        coffee.crema.settings.Setting.SCALE_STANDBY.takeIf { standby },
        coffee.crema.settings.Setting.SCALE_FLOW_SMOOTHING.takeIf { smoothing },
        coffee.crema.settings.Setting.SCALE_AUTO_STOP.takeIf { autoStop },
    )
    return if (reported.all { it in this }) this else this + reported
}

/** The row gate for [setting] on this device (§7.6). */
fun MainUiState.gate(setting: coffee.crema.settings.Setting): coffee.crema.ui.components.RowGate {
    // Follow mode (grinder-ble §5.2): the collar sets Brew's grind, so the
    // stepper is locked until the user pauses following.
    if (setting == coffee.crema.settings.Setting.QC_GRIND && grinderFollow.status.collarSetsGrind()) {
        return coffee.crema.ui.components.RowGate(editable = false, note = FOLLOW_GATE_NOTE)
    }
    if (mirror == null) return coffee.crema.ui.components.RowGate.Open
    // The hub follows its grinder: its collar sets the grind, and the hub
    // would refuse this device's dial (owner decision 5).
    if (setting == coffee.crema.settings.Setting.QC_GRIND) {
        hubGrinderFollowing()?.let { g ->
            return coffee.crema.ui.components.RowGate(editable = false, note = coffee.crema.machine.grindFollowsMessage(g, remoteHubLabel()))
        }
    }
    val a = availability(setting)
    return coffee.crema.ui.components.RowGate(editable = a.editable, unknown = a == SettingAvailability.UNKNOWN, note = availabilityNote(setting))
}

/** The Reset preferences row's title: a remote resets only its own (§7.6). */
fun resetPreferencesTitle(ui: MainUiState): String =
    if (ui.mirror != null) "Reset this device's preferences" else "Reset preferences"

/** What a readout shows for a value this device doesn't know (§7.2). */
const val UNKNOWN_VALUE = "—"
