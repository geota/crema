package coffee.crema.ui

import coffee.crema.beans.bagStock
import coffee.crema.beans.beanDaysOffRoast
import coffee.crema.beans.isFrozen
import coffee.crema.core.BagStock
import coffee.crema.core.MmrRegister
import coffee.crema.machine.ConfigEcho
import coffee.crema.machine.MachineCommand
import coffee.crema.profiles.CremaProfile
import coffee.crema.settings.ConfigSnapshot
import coffee.crema.settings.GrinderUpdate
import coffee.crema.settings.MilkProbeUpdate
import coffee.crema.settings.MirroredSettings
import coffee.crema.settings.Setting
import coffee.crema.settings.VesselsUpdate
import coffee.crema.settings.setting
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json

/**
 * The VM side of hub / remote config (MainViewModel breakup step 7): the
 * hub's numbered config snapshot for its remotes, a remote's mirror slice
 * (applied snapshots, pending relayed edits), the slice's lifetime across
 * role starts, and the switches between roles, with the T6 "use the hub's
 * settings?" adoption on leaving the remote role (spec §7.5). The transport,
 * relay and pairing stay in [ProxyController], which this drives.
 */
internal class RemoteConfigController(
    private val proxy: ProxyController,
    private val json: Json,
    private val scope: CoroutineScope,
    private val uiState: () -> MainUiState,
    private val updateUi: ((MainUiState) -> MainUiState) -> Unit,
    private val effectiveState: () -> MainUiState,
    private val appendLog: (String) -> Unit,
    private val notify: (String) -> Unit,
    /** Hand the core the inputs that follow settings, from a state (spec §7.4). */
    private val pushCoreInputs: (MainUiState) -> Unit,
    private val persistPrefsNow: suspend () -> Unit,
    private val profileJson: (String) -> String?,
    private val isBuiltinProfile: (String) -> Boolean,
    private val hasProfile: (String) -> Boolean,
    private val adoptCustomProfile: suspend (String) -> Unit,
    private val persistLibraryNow: suspend () -> Unit,
    /** The live readings (kept out of the UI state), for the snapshot's
     *  grinder, dose follow and containers. */
    private val live: () -> LiveTelemetry = { LiveTelemetry() },
    /** A pending edit was refused or dropped: the views built over it (this
     *  remote's cup) read the hub's values again (#662). */
    private val onPendingSettled: () -> Unit = {},
    /** The hub's weight estimate model row (#747), for the snapshot. */
    private val hubRetention: () -> coffee.crema.core.RetentionView? = { null },
    /** A remote got the hub's model (#747): its core and its row take it. */
    private val onHubRetention: (coffee.crema.core.RetentionView?) -> Unit = {},
    /** The core's first-step guard, for the snapshot. */
    private val firstStepGuard: () -> Boolean = { false },
    /** A remote got the hub's: its core numbers the shot's steps by it. */
    private val onFirstStepGuard: (Boolean) -> Unit = {},
    private val editLibraryState: ((MainUiState) -> MainUiState) -> Unit = updateUi,
    /** The hub's recipe fields, as its core builds them (#859); null when this device runs no recipes. */
    private val hubRecipeFields: () -> kotlinx.serialization.json.JsonObject? = { null },
) {
    // ── The hub's snapshot ───────────────────────────────────────────────────

    /** A one-line roaster · name · freshness summary of the active bean for the
     *  config snapshot (issue 05) so a mirror can render the bean chip even when
     *  the bean isn't in its own library. Mirrors `beanLine` on the Brew screen. */
    private fun activeBeanSummaryLine(): String? {
        val ui = uiState()
        val bean = ui.beans.firstOrNull { it.id == ui.activeBeanId } ?: return null
        val roaster = ui.roasters.firstOrNull { it.id == bean.roasterId }?.name
        val days = beanDaysOffRoast(bean)
        return listOfNotNull(
            roaster,
            bean.name,
            when {
                bean.isFrozen -> "Frozen"
                days != null -> "${days}d off roast"
                else -> null
            },
        ).joinToString(" · ").ifBlank { null }
    }

    /** Build the primary's session-config snapshot JSON for a mirror (see
     *  [ConfigSnapshot]) — sourced from the live [MainUiState] so it reflects any
     *  unsaved in-session change. Fed to the relay as its config source (see [ProxyController]). */
    fun configSnapshotJson(): String = runCatching {
        // Read and numbered in one step, on Main (§6.1): a remote drops a
        // snapshot at or below the last rev it applied.
        val ui = uiState()
        val rev = configRev++
        val recipes = hubRecipeFields()
        json.encodeToString(
            ConfigSnapshot.serializer(),
            ConfigSnapshot(
                activeProfileId = ui.activeProfileId,
                // Custom profiles only (issue 05): a mirror already has every
                // built-in by id, so we don't ship those — keeps the frame lean
                // while still covering the profile a secondary couldn't otherwise show.
                activeProfileJson = ui.activeProfileId
                    ?.takeIf { !isBuiltinProfile(it) }
                    ?.let { profileJson(it) },
                activeBeanId = ui.activeBeanId,
                activeBeanSummary = activeBeanSummaryLine(),
                activeBagEmpty = ui.beans.firstOrNull { it.id == ui.activeBeanId }?.let { bagStock(it) == BagStock.Empty } ?: false,
                // What a remote's unsaved-grind marker and Save compare with (S8).
                activeBagName = ui.activeBag()?.name,
                activeBagRoaster = ui.activeBag()?.roasterId?.let { id -> ui.roasters.firstOrNull { it.id == id }?.name },
                activeBagGrind = ui.savedGrindForBrew(),
                // The hub's own active grinder (#488): a remote shows its name and scale.
                activeGrinderId = ui.activeGrinder()?.id,
                activeGrinderName = ui.activeGrinder()?.name,
                activeGrinderScale = ui.activeGrinder()?.scale,
                stopOnWeight = ui.stopOnWeight,
                autoTare = ui.autoTare,
                maxShotDurationS = ui.maxShotDurationS,
                qcSteamTimeS = ui.qcSteamTimeS,
                qcSteamFlowMlS = ui.qcSteamFlowMlS,
                qcSteamTempC = ui.qcSteamTempC,
                qcHotWaterTempC = ui.qcHotWaterTempC,
                qcHotWaterVolumeMl = ui.qcHotWaterVolumeMl,
                qcHotWaterMode = ui.qcHotWaterMode,
                qcHotWaterTimeS = ui.qcHotWaterTimeS,
                qcHotWaterTimeNoLimit = ui.qcHotWaterTimeNoLimit,
                qcHotWaterRatio = ui.qcHotWaterRatio,
                hotWaterTarget = ui.hotWaterTarget,
                startPolicy = ui.startPolicy,
                // As it stands now: a remote counts from when it gets this,
                // so the two clocks needn't agree (#1485).
                timeToReady = ui.timeToReadyAt(System.currentTimeMillis()),
                retention = hubRetention(),
                firstStepGuard = firstStepGuard(),
                qcFlushTimeS = ui.qcFlushTimeS,
                qcFlushTempC = ui.qcFlushTempC,
                qcGrind = ui.qcGrind,
                // This cup and what it resolves to (#663): a remote shows the
                // resolved cup with its sources, lays its edits over the
                // changes, and relays only what it changes (#751 review).
                cup = ui.resolvedCup?.let { coffee.crema.core.HubCup(changes = ui.cupChanges(), resolved = it) },
                primaryName = deviceLabel(),
                authority = "primary",
                rev = rev,
                steamEco = ui.steamEco,
                steamTwoTap = ui.steamTwoTap,
                fanThresholdC = ui.fanThresholdC,
                waterRefillPointMm = ui.refillPointMm(),
                heaterVoltage = ui.de1MachineInfo[MmrRegister.HeaterVoltage]?.toInt(),
                flowMultiplier = ui.de1MachineInfo[MmrRegister.CalibrationFlowMultiplier]?.let { it.toInt() / 1000f },
                lineFrequencyHz = ui.lineFreqHz,
                lineFrequencyOverride = ui.lineFreqOverride,
                cupWarmerTempC = ui.de1MachineInfo[MmrRegister.CupWarmerTemp]?.toInt(),
                volumeStopWithScale = ui.volumeStopWithScale,
                requireScale = ui.requireScale,
                preFlush = ui.preFlush,
                steamPurge = ui.steamPurge,
                idleSleepMin = ui.idleSleepMin,
                grinder = grinderSnapshot(ui, live().grinderReading),
                doseFollow = ui.hubDoseFollow(live()),
                milkProbe = ui.milkProbe,
                vessels = ui.vesselsSnapshot(live()),
                containers = ui.containers.toList(),
                steamMilk = ui.steamMilkSnapshot(),
                doseScale = doseScaleSnapshot(ui),
                brewScale = brewScaleSnapshot(ui),
                machineSchedule = ui.machineSchedule,
                recipeMenu = recipes?.get("recipeMenu"),
                recipeRun = recipes?.get("recipeRun"),
                // This build takes a remote's taps wherever it sends its recipes.
                recipeTaps = true.takeIf { recipes != null },
                steamStepTaps = true.takeIf { recipes != null },
                lastRun = recipes?.get("lastRun"),
                pickLock = recipes?.get("pickLock"),
                recipeSave = recipes?.get("recipeSave"),
                waterPour = recipes?.get("waterPour"),
            ),
        )
    }.getOrDefault("")

    /** The hub's grinder block on its own, for a `Frame.Grinder` (grinder-ble
     *  §6.2): numbered from the snapshots' counter, on Main like them, so a
     *  remote keeps the newer of the two. */
    fun grinderUpdateJson(): String = runCatching {
        val rev = configRev++
        json.encodeToString(GrinderUpdate.serializer(), GrinderUpdate(rev = rev, grinder = grinderSnapshot(uiState(), live().grinderReading)))
    }.getOrDefault("")

    /** The hub's dose follow on its own, for a `Frame.DoseFollow` (#667):
     *  numbered from the snapshots' counter, on Main like them. */
    fun doseFollowUpdateJson(): String = runCatching {
        val rev = configRev++
        val ui = uiState()
        json.encodeToString(
            coffee.crema.settings.DoseFollowUpdate.serializer(),
            coffee.crema.settings.DoseFollowUpdate(rev = rev, doseFollow = ui.hubDoseFollow(live()), doseScale = doseScaleSnapshot(ui)),
        )
    }.getOrDefault("")

    /** The hub's milk probe on its own, for a `Frame.MilkProbe` (#853):
     *  numbered from the snapshots' counter, on Main like them. */
    fun milkProbeUpdateJson(): String = runCatching {
        val rev = configRev++
        json.encodeToString(MilkProbeUpdate.serializer(), MilkProbeUpdate(rev = rev, milkProbe = uiState().milkProbe))
    }.getOrDefault("")

    /** The containers on the hub's scales on their own, for a `Frame.Vessels`
     *  (#677): numbered from the snapshots' counter, on Main like them. */
    fun vesselsUpdateJson(): String = runCatching {
        val vessels = uiState().vesselsSnapshot(live())
        json.encodeToString(VesselsUpdate.serializer(), VesselsUpdate(rev = configRev++, vessels = vessels))
    }.getOrDefault("")

    /** The next config snapshot's (or grinder update's) `rev`: a plain counter from 0 (Main only). */
    private var configRev = 0L

    // ── A remote's mirror slice ──────────────────────────────────────────────

    /** What of the hub's last applied snapshot, and of the edits over it, the core got; null: nothing since the role began. */
    private var pushedInputs: Any? = null

    /** This snapshot without its number and what a remote only shows: readings, and the hub's recipes and run. */
    private fun ConfigSnapshot.settingsOnly() = copy(
        rev = 0, waterPour = null, timeToReady = null, vessels = null, grinder = null, doseFollow = null, milkProbe = null,
        recipeMenu = null, recipeRun = null, lastRun = null, pickLock = null, recipeSave = null,
    )

    /**
     * Apply a hub's pushed [ConfigSnapshot] on this remote: it goes into the
     * mirror slice only, never into this device's own values, so nothing a
     * hub sends is ever persisted here (spec §7.2, I1). Dropped when there is
     * no slice (this device isn't a remote) or the slice is frozen. The
     * custom-profile overlay (issue 05) shows the hub's profile even when this
     * device never saved it.
     */
    fun applyRemoteConfig(jsonStr: String) {
        val mirror = uiState().mirror
        if (mirror == null || mirror.frozen) {
            appendLog("Config snapshot dropped: ${if (mirror == null) "not a remote" else "leaving the remote role"}")
            return
        }
        val cfg = runCatching { json.decodeFromString(ConfigSnapshot.serializer(), jsonStr) }.getOrElse {
            appendLog("Config snapshot parse failed: ${it.message}")
            return
        }
        if (mirror.isStale(cfg.rev)) {
            appendLog("Config snapshot ${cfg.rev} dropped: ${mirror.lastRev} already applied")
            return
        }
        val overlay = cfg.activeProfileJson?.let { raw ->
            runCatching { json.decodeFromString(CremaProfile.serializer(), raw) }.getOrElse {
                appendLog("Mirror profile overlay parse failed: ${it.message}")
                null
            }
        }
        val recipes = runCatching { readHubRecipes(cfg) }.getOrElse {
            appendLog("The hub's recipes are unreadable: ${it.javaClass.simpleName}")
            null
        }
        updateUi { s ->
            val m = s.mirror?.takeUnless { it.frozen || it.isStale(cfg.rev) } ?: return@updateUi s
            s.copy(mirror = m.applied(cfg, overlay, cfg.activeProfileJson, recipes))
        }
        // The remote's core follows the hub's values (§7.4) as they change: a
        // pour's snapshots, one a second, differ only in how much is in. One
        // that ends an edit shown over them, or the first since the link came
        // back, always goes: what the core has may be the edit's.
        val settles = mirror.lastRev == null || mirror.unconfirmed.isNotEmpty() || mirror.cupHeld
        val inputs = cfg.settingsOnly() to uiState().mirror?.run { Triple(pending, unconfirmed, cupHeld) }
        if (settles || inputs != pushedInputs) {
            pushedInputs = inputs
            pushCoreInputs(effectiveState())
            onHubRetention(cfg.retention)
            onFirstStepGuard(cfg.firstStepGuard ?: false)
        }
        appendLog("Config from the hub applied (profile ${cfg.activeProfileId})")
    }

    /**
     * Apply a hub's grinder block sent between snapshots ([grinderUpdateJson]):
     * only the slice's grinder changes. Dropped like a snapshot when this
     * device isn't a remote or is leaving the role, and when the slice
     * already shows a newer block.
     */
    fun applyRemoteGrinder(jsonStr: String) {
        val mirror = uiState().mirror
        if (mirror == null || mirror.frozen) return
        val update = runCatching { json.decodeFromString(GrinderUpdate.serializer(), jsonStr) }.getOrElse {
            // The class only: kotlinx's message can echo the JSON (as NoiseFrameLink logs).
            appendLog("Grinder update parse failed: ${it.javaClass.simpleName}")
            return
        }
        updateUi { s ->
            val m = s.mirror?.takeUnless { it.frozen } ?: return@updateUi s
            s.copy(mirror = m.grinderApplied(update))
        }
    }

    /**
     * Apply a hub's dose follow sent between snapshots ([doseFollowUpdateJson],
     * #667): only the slice's dose follow changes. Dropped like a grinder
     * block when this device isn't a remote, is leaving the role, or already
     * shows a newer view.
     */
    fun applyRemoteDoseFollow(jsonStr: String) {
        val mirror = uiState().mirror
        if (mirror == null || mirror.frozen) return
        val update = runCatching { json.decodeFromString(coffee.crema.settings.DoseFollowUpdate.serializer(), jsonStr) }.getOrElse {
            appendLog("Dose follow update parse failed: ${it.javaClass.simpleName}")
            return
        }
        updateUi { s ->
            val m = s.mirror?.takeUnless { it.frozen } ?: return@updateUi s
            s.copy(mirror = m.doseFollowApplied(update))
        }
    }

    /** Apply a hub's milk probe sent between snapshots ([milkProbeUpdateJson],
     *  #853), under [applyRemoteDoseFollow]'s rules. */
    fun applyRemoteMilkProbe(jsonStr: String) {
        val mirror = uiState().mirror
        if (mirror == null || mirror.frozen) return
        val update = runCatching { json.decodeFromString(MilkProbeUpdate.serializer(), jsonStr) }.getOrElse {
            appendLog("Milk probe update parse failed: ${it.javaClass.simpleName}")
            return
        }
        updateUi { s ->
            val m = s.mirror?.takeUnless { it.frozen } ?: return@updateUi s
            s.copy(mirror = m.milkProbeApplied(update))
        }
    }

    /** Apply the hub's containers sent between snapshots ([vesselsUpdateJson],
     *  #677), under [applyRemoteDoseFollow]'s rules. */
    fun applyRemoteVessels(jsonStr: String) {
        val mirror = uiState().mirror
        if (mirror == null || mirror.frozen) return
        val update = runCatching { json.decodeFromString(VesselsUpdate.serializer(), jsonStr) }.getOrElse {
            appendLog("Containers update parse failed: ${it.javaClass.simpleName}")
            return
        }
        updateUi { s ->
            val m = s.mirror?.takeUnless { it.frozen } ?: return@updateUi s
            s.copy(mirror = m.vesselsApplied(update))
        }
    }

    /**
     * A role is starting ([ProxyController], before its transport is built):
     * the mirror slice exists exactly while this device is a remote (I6). A
     * re-find (a remote dialing its hub at a new address) keeps the slice,
     * marked reconnecting; any other start of the remote role gets an empty
     * one, and every other role drops it.
     */
    fun onRoleStarting(role: String, refind: Boolean) {
        pushedInputs = null
        val wasRemote = uiState().mirror != null
        // Any switch cancels an open T6 confirmation (a refusal, a re-find):
        // nothing is adopted (spec §7.5 step 3). The dialog goes, the slice
        // unfreezes and the re-find is released, so the user can leave again.
        val cancelled = pendingLeave != null || uiState().mirror?.frozen == true
        if (cancelled) {
            pendingLeave = null
            appendLog("Leaving the hub cancelled: another mode switch ran")
        }
        updateUi { s ->
            when {
                role != "secondary" -> s.copy(mirror = null, adoptPrompt = null)
                refind && s.mirror != null -> s.copy(mirror = s.mirror.reconnectingNow().copy(frozen = false), adoptPrompt = null)
                else -> s.copy(mirror = MirroredSettings(hubName = s.multiDevice.mirroringPrimaryName), adoptPrompt = null)
            }
        }
        if (cancelled) {
            // After this start returns: releasing the hold re-evaluates the re-find.
            scope.launch { proxy.holdRefind(false) }
            // A refusal explains itself; still a remote, say why nothing happened.
            if (role == "secondary") notify("Couldn't leave ${uiState().remoteHubLabel()} — try again")
        }
        // Leaving the remote role: the core goes back to this device's own values.
        if (wasRemote && role != "secondary") pushCoreInputs(effectiveState())
    }

    /**
     * Show a relayed config edit on this remote until the hub answers (spec
     * §7.3): it goes into the slice as pending, never into own values. The
     * returned echo settles it with the hub's answer.
     */
    fun showPending(cmd: MachineCommand.Config): ConfigEcho {
        uiState().mirror?.takeIf { it.frozen }?.let { return ConfigEcho.refused("Leaving ${uiState().remoteHubLabel()}") }
        var generation = 0L
        updateUi { s ->
            val m = s.mirror?.takeUnless { it.frozen } ?: return@updateUi s
            val (next, gen) = m.withPending(cmd)
            generation = gen
            s.copy(mirror = next)
        }
        if (generation == 0L) return ConfigEcho.NONE
        val key = cmd.setting()
        return ConfigEcho { outcome ->
            updateUi { s ->
                val m = s.mirror?.takeUnless { it.frozen } ?: return@updateUi s
                s.copy(mirror = m.settled(key, generation, outcome))
            }
            // A refused (or dropped) edit left this remote's cup showing a
            // target the hub won't stop at until the next snapshot (#751's
            // re-review). An accepted one stays shown until the snapshot that
            // carries it: re-reading now would show the hub's old value.
            if (outcome is coffee.crema.machine.CommandOutcome.Refused || outcome is coffee.crema.machine.CommandOutcome.Unknown) onPendingSettled()
        }
    }

    // ── Live mode switches (M2 — no restart) ─────────────────────────────────

    /** Become a standalone NORMAL device. On a remote this is Stop, which
     *  leaves the remote role like Connect directly. */
    fun switchToNormal() {
        if (proxy.state.value.role == "secondary") leaveRemote("normal") else proxy.switchToNormal()
    }

    /** Connect through the hub at [host]:[port]: the picker's "Connect through". */
    fun switchToSecondary(host: String, port: Int) = proxy.switchToSecondary(host, port)

    /** A remote whose hub is unreachable, or no longer holds the DE1, connects
     *  the machine itself. */
    fun connectDirectly() {
        if (proxy.state.value.role == "secondary") leaveRemote("normal")
    }

    /**
     * The Hub mode switch (Settings ▸ Multi-device). On makes this device the
     * hub; on a remote whose hub is gone it leaves the remote role first. Off
     * frees the machine: the hub steps down without reconnecting, so another
     * device can connect. Refused on a remote whose hub holds the DE1
     * ([hubModeBlockedReason]) and, by the controller, during a firmware flash.
     * A discovered hub's advertisement only warns ([discoveredHubWarning]):
     * the switch asks first, and [anyway] is the user's "Turn on anyway".
     */
    fun setHubMode(on: Boolean, anyway: Boolean = false) {
        val role = proxy.state.value.role
        if (!on) {
            if (role == "primary") proxy.setHubMode(false)
            return
        }
        uiState().hubModeBlockedReason()?.let { reason ->
            notify(reason)
            return
        }
        if (!anyway) {
            uiState().discoveredHubWarning()?.let { warning ->
                notify(warning)
                return
            }
        }
        when (role) {
            "primary" -> Unit
            "secondary" -> leaveRemote("primary")
            else -> proxy.setHubMode(true)
        }
    }

    /** A remote → standalone in progress, waiting on [adoptPrompt]'s answer. */
    private class PendingLeave(val next: String, val epoch: Long, val snapshot: ConfigSnapshot, val changes: Set<Setting>)

    private var pendingLeave: PendingLeave? = null

    /**
     * Leave the remote role for [next] (`"normal"` or `"primary"`): Stop,
     * Connect directly and Hub mode on with the hub gone all end here (T6,
     * spec §7.5).
     *
     * 1. Freeze the slice: it stays on screen, but frames, edits and the
     *    re-find stop. Only its last applied snapshot can be adopted.
     * 2. If that snapshot differs from this device's own adoptable values,
     *    ask ([adoptPrompt]); else go on with "keep mine".
     * 3. Commit under the mode lock, only if no other switch ran meanwhile
     *    (a refusal, a re-find): adopt and save, awaited, then drop the slice,
     *    re-push the core inputs and switch, so the first sweep writes the
     *    chosen values (I3).
     */
    private fun leaveRemote(next: String) {
        val m = uiState().mirror
        if (m == null) {
            if (next == "primary") proxy.setHubMode(true) else proxy.switchToNormal()
            return
        }
        if (m.frozen) return // already leaving
        val epoch = proxy.modeEpoch
        proxy.holdRefind(true)
        updateUi { s -> s.copy(mirror = s.mirror?.copy(frozen = true)) }
        val snapshot = m.snapshot
        val changes = snapshot?.let { adoptableChanges(uiState(), it) }.orEmpty()
        if (snapshot == null || changes.isEmpty()) {
            commitLeave(next, epoch, adopt = null, changes = emptySet())
            return
        }
        pendingLeave = PendingLeave(next, epoch, snapshot, changes)
        updateUi { it.copy(adoptPrompt = AdoptPrompt(it.remoteHubLabel(), changes.size)) }
    }

    /** The T6 confirmation's answer: "Use <hub>'s" ([useHub]) or "Keep mine"
     *  (also what dismissing it means). */
    fun resolveAdoption(useHub: Boolean) {
        // The dialog always closes, even when a switch already cancelled the leave.
        updateUi { it.copy(adoptPrompt = null) }
        val leave = pendingLeave ?: return
        pendingLeave = null
        commitLeave(leave.next, leave.epoch, if (useHub) leave.snapshot else null, leave.changes)
    }

    private fun commitLeave(next: String, epoch: Long, adopt: ConfigSnapshot?, changes: Set<Setting>) {
        val hub = uiState().remoteHubLabel()
        proxy.applyModeIfEpoch(
            next, epoch,
            before = {
                if (adopt != null) {
                    adoptHubSettings(adopt, changes)
                    persistPrefsNow()
                    persistLibraryNow()
                }
                updateUi { it.copy(mirror = null) }
                pushCoreInputs(effectiveState())
            },
            onStale = {
                // Another switch ran first, or a firmware flash refused this
                // one (R2): this device may still be a remote. Unless a switch
                // already cancelled the leave (onRoleStarting), unfreeze and
                // say so. After a flash refusal nothing else will.
                val stillLeaving = uiState().mirror?.frozen == true
                proxy.holdRefind(false)
                updateUi { s -> s.copy(mirror = s.mirror?.copy(frozen = false)) }
                if (stillLeaving && proxy.state.value.role == "secondary") notify("Couldn't leave $hub — try again")
            },
        )
    }

    /** Take the hub's [changes] from [cfg] as this device's own (spec §7.5
     *  step 4): a custom profile into the library first, the bean only if
     *  this library has it. */
    private suspend fun adoptHubSettings(cfg: ConfigSnapshot, changes: Set<Setting>) {
        if (Setting.ACTIVE_PROFILE in changes) {
            val id = cfg.activeProfileId
            val json = uiState().mirror?.profileJson
            if (id != null && !hasProfile(id) && json != null) adoptCustomProfile(json)
        }
        val profileKnown = cfg.activeProfileId?.let { hasProfile(it) } ?: true
        val take = if (profileKnown) changes else changes - Setting.ACTIVE_PROFILE
        editLibraryState { s -> adopt(s, cfg, take, hasBean = { id -> s.beans.any { it.id == id } }) }
        appendLog("Adopted ${take.size} settings from the hub")
    }
}

/**
 * The hub's grinder block (grinder-ble §6.2), or null with no grinder linked
 * or connected. Only display fields: never the serial, the Wi-Fi name or the
 * Bluetooth address (the same rule the relay keeps for the grinder's GATT).
 */
/** The hub's dose scale for a snapshot (#667), from its core's dose follow:
 *  connected while the view isn't Off or Stale; null with no dose scale. */
internal fun brewScaleSnapshot(ui: MainUiState): coffee.crema.settings.DoseScaleSnapshot? {
    val connected = ui.scaleState == coffee.crema.ble.ScaleBleManager.State.READY
    if (ui.rememberedScaleAddress == null && !connected) return null
    return coffee.crema.settings.DoseScaleSnapshot(
        connected = connected,
        name = ui.scaleName ?: ui.rememberedScaleName,
        shortId = coffee.crema.ui.components.shortScaleId(ui.rememberedScaleAddress),
    )
}

internal fun doseScaleSnapshot(ui: MainUiState): coffee.crema.settings.DoseScaleSnapshot? {
    val linked = ui.doseScale.link == coffee.crema.ble.ScaleBleManager.State.READY
    val view = ui.doseFollow
    val viewConnected = view != null && view.status != coffee.crema.core.DoseFollowStatus.Off && view.status != coffee.crema.core.DoseFollowStatus.Stale
    if (ui.doseScale.rememberedAddress == null && !linked && view?.scaleName == null) return null
    return coffee.crema.settings.DoseScaleSnapshot(
        connected = linked || viewConnected,
        name = ui.doseScale.rememberedName ?: view?.scaleName,
        shortId = coffee.crema.ui.components.shortScaleId(ui.doseScale.rememberedAddress),
    )
}

internal fun grinderSnapshot(ui: MainUiState, reading: coffee.crema.core.GrinderReading?): coffee.crema.settings.GrinderSnapshot? {
    val g = ui.connectedGrinder
    val f = ui.grinderFollow
    val connected = g.status == GrinderLinkStatus.LIVE || g.status == GrinderLinkStatus.WAITING
    val follow = f.status.takeIf { it != coffee.crema.core.FollowStatus.Off }
    if (!connected && follow == null) return null
    val record = (f.grinder_id ?: ui.grinderLinkedId)?.let { id -> ui.grinders.firstOrNull { it.id == id } }
    val live = reading?.takeIf { connected }
    return coffee.crema.settings.GrinderSnapshot(
        connected = connected,
        model = g.model?.let { grinderModelName(it) },
        state = live?.state?.string,
        follow = follow?.string,
        setting = f.grind ?: live?.setting?.value,
        grindRpm = (f.grind_rpm ?: live?.grind_rpm)?.toInt(),
        feedRpm = live?.feed_rpm?.toInt(),
        grinderId = record?.id,
        grinderName = record?.name,
        lastGrindMs = g.lastGrind?.duration_ms?.toInt(),
        lastGrindSetting = g.lastGrind?.setting?.value,
    )
}

