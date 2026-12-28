package coffee.crema.settings

import coffee.crema.core.BrewDoseView
import coffee.crema.core.CupDoseFrom
import coffee.crema.core.RecipeShotView
import coffee.crema.core.RelayBrewDoseSet
import coffee.crema.core.RelayShotStepSet
import coffee.crema.core.RelaySteamStepSet
import coffee.crema.core.SteamStepView
import coffee.crema.core.SteamTimeSource
import coffee.crema.core.YieldTarget
import coffee.crema.machine.CommandOutcome
import coffee.crema.machine.MachineCommand
import coffee.crema.profiles.CremaProfile

/** A relayed edit shown on a remote until the hub answers (spec §7.3).
 *  [generation] orders edits: an answer settles only the latest one. */
data class PendingEdit(val command: MachineCommand.Config, val generation: Long)

/**
 * A remote's mirror slice (spec §7.2): the hub's values as last received,
 * held in memory only and never persisted. `MainUiState.mirror` is non-null
 * exactly while the device is a remote (I6), and the screens show the slice
 * laid over the device's own values (`MainUiState.effective()`).
 */
data class MirroredSettings(
    /** The last applied snapshot; null before the first one arrives. */
    val snapshot: ConfigSnapshot? = null,
    /** The hub's custom active profile, decoded for display only. */
    val profileOverlay: CremaProfile? = null,
    /** The raw JSON behind [profileOverlay], for adoption at T6. */
    val profileJson: String? = null,
    /** A one-line summary of the hub's active bean. */
    val beanSummary: String? = null,
    /** Relayed edits awaiting the hub's answer, by setting. */
    val pending: Map<Setting, PendingEdit> = emptyMap(),
    /** Edits the hub never answered: kept on screen until the next snapshot. */
    val unconfirmed: Set<Setting> = emptySet(),
    /**
     * This cup's edit was accepted before any snapshot after it arrived: the
     * cup it showed stays until the hub's next snapshot, which carries it
     * (#806). Any re-read in that window showed the hub's old cup (#881's
     * relay flake), not only the settle's. An edit whose snapshot came first,
     * a v4 hub's order, holds nothing: that snapshot already shows the hub's.
     */
    val cupHeld: Boolean = false,
    /** The link to the hub is redialing. */
    val reconnecting: Boolean = false,
    /** When the link dropped (wall clock), until the next Welcome: the hub's run stands still there. */
    val lostAtMs: Long? = null,
    /** The hub's name, from its Welcome. */
    val hubName: String = "",
    /** Leaving the remote role (T6): frames and edits are dropped, the slice stays shown. */
    val frozen: Boolean = false,
    /** The `rev` of the last applied snapshot; reset on each Welcome. */
    val lastRev: Long? = null,
    /** The hub's time to ready (#671) and when it came, on this device's
     *  clock. A snapshot that only repeats it leaves both, so the countdown
     *  runs on undisturbed (#1485). */
    val timeToReady: coffee.crema.core.TimeToReadyView? = null,
    val timeToReadyFromWallMs: Long? = null,
    /** The hub's grinder block (grinder-ble §6.2): from a snapshot, or from a
     *  `GrinderUpdate` sent between snapshots; null = none. */
    val grinder: GrinderSnapshot? = null,
    /** The `rev` [grinder] came with (a snapshot's or an update's); reset on each Welcome. */
    val grinderRev: Long? = null,
    /** The hub's dose follow and dose scale (#667): from a snapshot, or a
     *  `DoseFollowUpdate` between snapshots. */
    val doseFollow: coffee.crema.core.DoseFollowView? = null,
    val doseScale: DoseScaleSnapshot? = null,
    /** The `rev` [doseFollow] came with; reset on each Welcome. */
    val doseRev: Long? = null,
    /** The hub's milk probe (#853): from a snapshot, or a `MilkProbeUpdate` between snapshots. */
    val milkProbe: coffee.crema.core.MilkProbeView? = null,
    /** The `rev` [milkProbe] came with; reset on each Welcome. */
    val milkProbeRev: Long? = null,
    /** The containers on the hub's scales (#677): from a snapshot, or a `VesselsUpdate` between snapshots. */
    val vessels: VesselsSnapshot? = null,
    /** The `rev` [vessels] came with; reset on each Welcome. */
    val vesselsRev: Long? = null,
    /** The hub's recipes, run and pick lock (#859), read by the core from the
     *  last snapshot of this session; null from a hub that sends none. */
    val recipes: coffee.crema.core.RecipeRelayFields? = null,
    /** The hub recipe picked on this remote, once the hub took it: while the
     *  hub has it armed, Brew shows it. A profile pick here clears it. */
    val pickedRecipe: String? = null,
    /** A tap on the hub's run waits for its answer (#860): its buttons wait too. */
    val recipeTapping: Boolean = false,
    /** The hub's Steam step as last set from here, until its snapshot shows it (#1207). */
    val steamStep: SteamStepEdit? = null,
    /** The hand brew's dose of the hub's run as last typed here, until its snapshot shows it (#1215). */
    val brewDose: BrewDoseEdit? = null,
    /** The one shot of the hub's recipe as last set here, until its snapshot shows it (#1494). */
    val shotStep: ShotStepEdit? = null,
    /** The last pending edit's generation. */
    val generation: Long = 0L,
) {
    /** Apply a decoded hub snapshot. Edits the hub never answered make way for
     *  its values now; edits still awaiting an answer stay on top. */
    fun applied(
        cfg: ConfigSnapshot,
        overlay: CremaProfile?,
        overlayJson: String?,
        recipes: coffee.crema.core.RecipeRelayFields? = null,
        nowWallMs: Long = System.currentTimeMillis(),
    ): MirroredSettings = copy(
        snapshot = cfg,
        profileOverlay = overlay,
        profileJson = overlay?.let { overlayJson },
        beanSummary = cfg.activeBeanSummary,
        pending = pending - unconfirmed,
        unconfirmed = emptySet(),
        cupHeld = false,
        recipes = recipes,
        steamStep = steamStep?.takeUnless { it.answered },
        brewDose = brewDose?.takeUnless { it.answered },
        shotStep = shotStep?.takeUnless { it.answered },
        lastRev = cfg.rev,
    ).let { if (it.isGrinderStale(cfg.rev)) it else it.copy(grinder = cfg.grinder, grinderRev = cfg.rev) }
        .let { if (it.isDoseStale(cfg.rev)) it else it.copy(doseFollow = cfg.doseFollow, doseScale = cfg.doseScale, doseRev = cfg.rev) }
        .milkProbeApplied(MilkProbeUpdate(cfg.rev, cfg.milkProbe))
        .vesselsApplied(VesselsUpdate(cfg.rev, cfg.vessels))
        .timeToReadyApplied(cfg.timeToReady, nowWallMs)

    /** `readyAtMs` is in the hub core's clock: the same one is the same view, some seconds on. */
    private fun timeToReadyApplied(view: coffee.crema.core.TimeToReadyView?, nowWallMs: Long): MirroredSettings {
        val repeats = view?.readyAtMs != null && view.readyAtMs == timeToReady?.readyAtMs &&
            view.countdownRate == timeToReady?.countdownRate
        return if (repeats) this else copy(timeToReady = view, timeToReadyFromWallMs = nowWallMs)
    }

    /** Apply a hub's dose follow sent on its own (#667), like [grinderApplied]. */
    fun doseFollowApplied(update: DoseFollowUpdate): MirroredSettings =
        if (isDoseStale(update.rev)) this else copy(doseFollow = update.doseFollow, doseScale = update.doseScale, doseRev = update.rev)

    /** Apply a hub's milk probe (#853), from either frame, like [grinderApplied]. */
    fun milkProbeApplied(update: MilkProbeUpdate): MirroredSettings =
        if (milkProbeRev != null && update.rev <= milkProbeRev) this else copy(milkProbe = update.milkProbe, milkProbeRev = update.rev)

    /** Apply the hub's containers (#677), from either frame, like [grinderApplied]. */
    fun vesselsApplied(update: VesselsUpdate): MirroredSettings =
        if (vesselsRev != null && update.rev <= vesselsRev) this else copy(vessels = update.vessels, vesselsRev = update.rev)

    /** Whether a dose follow numbered [rev] is older than, or the same as, the one shown. */
    fun isDoseStale(rev: Long): Boolean = doseRev != null && rev <= doseRev

    /** Apply a hub's grinder block sent on its own. Only the grinder changes:
     *  it isn't a snapshot, so pending and unconfirmed edits stay. Dropped
     *  when a newer block, from either frame, is already shown. */
    fun grinderApplied(update: GrinderUpdate): MirroredSettings =
        if (isGrinderStale(update.rev)) this else copy(grinder = update.grinder, grinderRev = update.rev)

    /** Whether a grinder block numbered [rev] is older than, or the same as,
     *  the one shown. A snapshot built before an update but delivered after
     *  it (an attach's) still applies; only its grinder block is kept back. */
    fun isGrinderStale(rev: Long): Boolean = grinderRev != null && rev <= grinderRev

    /** Whether a snapshot with [rev] is older than, or the same as, the last
     *  applied one. Every v4 snapshot has a rev. */
    fun isStale(rev: Long): Boolean = lastRev != null && rev <= lastRev

    /** The link dropped: pending edits become unconfirmed, never resent (§7.3). */
    fun reconnectingNow(atMs: Long = System.currentTimeMillis()): MirroredSettings =
        copy(reconnecting = true, lostAtMs = lostAtMs ?: atMs, unconfirmed = unconfirmed + pending.keys)

    /** A new Welcome: the hub's `rev` counter may have started over, and its
     *  run may be over, so its recipes wait for this session's first snapshot. */
    fun welcomed(hubName: String): MirroredSettings =
        copy(
            reconnecting = false, lostAtMs = null, recipes = null, steamStep = null, brewDose = null, shotStep = null, lastRev = null, grinderRev = null, doseRev = null, milkProbe = null, milkProbeRev = null,
            vessels = null, vesselsRev = null,
            hubName = hubName.ifBlank { this.hubName },
        )

    /** Show [cmd] until the hub answers; returns the slice and the edit's generation. */
    fun withPending(cmd: MachineCommand.Config): Pair<MirroredSettings, Long> {
        val gen = generation + 1
        val key = cmd.setting()
        return copy(generation = gen, pending = pending + (key to PendingEdit(cmd, gen)), unconfirmed = unconfirmed - key) to gen
    }

    /** Show the hub's Steam step [stepId] set to [set] until it answers; with the edit's generation. */
    fun withSteamStep(stepId: String, set: RelaySteamStepSet?): Pair<MirroredSettings, Long> {
        val gen = generation + 1
        return copy(generation = gen, steamStep = SteamStepEdit(stepId, set, gen)) to gen
    }

    /** The hub answered the Steam step's edit made at [generation]; a later one wins.
     *  An accepted edit stays until a snapshot has it, which may have come first. */
    fun steamStepSettled(generation: Long, accepted: Boolean): MirroredSettings {
        val edit = steamStep?.takeIf { it.generation == generation } ?: return this
        val shown = snapshot?.steamMilk?.view?.step?.let { it == edit.over(it) } == true
        return copy(steamStep = edit.copy(answered = true).takeIf { accepted && !shown })
    }

    /** Show the hand brew's dose of the hub's run [runId] as [set] until the hub answers; with the edit's generation. */
    fun withBrewDose(runId: String, set: RelayBrewDoseSet?): Pair<MirroredSettings, Long> {
        val gen = generation + 1
        return copy(generation = gen, brewDose = BrewDoseEdit(runId, set, gen)) to gen
    }

    /** The hub answered the dose typed at [generation], as [steamStepSettled]. */
    fun brewDoseSettled(generation: Long, accepted: Boolean): MirroredSettings {
        val edit = brewDose?.takeIf { it.generation == generation } ?: return this
        val shown = recipes?.recipeRun?.let { run -> run.brewDose?.let(edit::shownBy) } == true
        return copy(brewDose = edit.copy(answered = true).takeIf { accepted && !shown })
    }

    /** Show Shot step [stepId] of the hub's run [runId] as [set] until the hub answers; with the edit's generation. */
    fun withShotStep(runId: String, stepId: String, set: RelayShotStepSet): Pair<MirroredSettings, Long> {
        val gen = generation + 1
        // A yield set right after a dose doesn't hide that the dose is still on its way.
        val before = shotStep?.takeIf { it.runId == runId && it.stepId == stepId && (set !is RelayShotStepSet.Dose && set != RelayShotStepSet.Reset) }
        val dose = before?.let { if (it.set is RelayShotStepSet.Dose) it else it.dose }
        return copy(generation = gen, shotStep = ShotStepEdit(runId, stepId, set, gen, dose = dose)) to gen
    }

    /** The hub answered the shot's edit made at [generation], as [steamStepSettled]. */
    fun shotStepSettled(generation: Long, accepted: Boolean): MirroredSettings {
        shotStep?.dose?.takeIf { it.generation == generation }?.let { dose ->
            return copy(shotStep = shotStep.copy(dose = dose.copy(answered = true).takeIf { accepted }))
        }
        val edit = shotStep?.takeIf { it.generation == generation } ?: return this
        // The dose set before it is another change.
        if (!accepted) return copy(shotStep = edit.dose)
        val shown = recipes?.recipeRun?.shot?.let(edit::shownBy) == true
        return copy(shotStep = edit.copy(answered = true).takeIf { !shown })
    }

    /** The hub answered the edit of [key] made at [generation]. A later edit of
     *  the same key wins; an unknown outcome keeps the value as unconfirmed. */
    fun settled(key: Setting, generation: Long, outcome: CommandOutcome): MirroredSettings {
        val edit = pending[key]?.takeIf { it.generation == generation } ?: return this
        return when (outcome) {
            CommandOutcome.Accepted, is CommandOutcome.BagPicked ->
                copy(pending = pending - key, cupHeld = cupHeld || (key == Setting.BREW_PARAMS && snapshot?.showsEdit(edit.command) != true))
            // The hub's cup, as its snapshot has it, shows again (#915).
            is CommandOutcome.Refused -> copy(pending = pending - key, cupHeld = cupHeld && key != Setting.BREW_PARAMS)
            is CommandOutcome.Unknown -> copy(unconfirmed = unconfirmed + key)
        }
    }
}

/** A remote's edit of the hub's Steam step for this cup, on its way or waiting for the hub's snapshot. */
data class SteamStepEdit(val stepId: String, val set: RelaySteamStepSet?, val generation: Long, val answered: Boolean = false) {
    /** [step] with this edit; its time from the milk is the hub's to say. */
    fun over(step: SteamStepView): SteamStepView {
        if (step.stepId != stepId) return step
        val seconds = (set as? RelaySteamStepSet.SteamS)?.seconds?.toFloat()
        return step.copy(
            setMilkG = (set as? RelaySteamStepSet.MilkG)?.grams?.toFloat(),
            setS = seconds,
            time = if (seconds == null) step.time else step.time.copy(seconds = seconds, source = SteamTimeSource.Typed),
        )
    }
}

/** A remote's dose for the hand brew of the hub's run, on its way or waiting for the hub's snapshot. */
data class BrewDoseEdit(val runId: String, val set: RelayBrewDoseSet?, val generation: Long, val answered: Boolean = false) {
    private val g: Float? get() = set?.let { it.tenthsG.toInt() / 10f }

    /** [dose] with this edit's number; what the water does with it is the hub's to say. */
    fun over(dose: BrewDoseView): BrewDoseView =
        g?.takeUnless { shownBy(dose) }?.let { dose.copy(g = it, from = CupDoseFrom.Typed, line = null, waterAction = null, backLabel = null) } ?: dose

    /** [dose], the hub's, has it. */
    fun shownBy(dose: BrewDoseView): Boolean {
        val typed = g ?: return dose.from != CupDoseFrom.Typed
        return dose.from == CupDoseFrom.Typed && kotlin.math.abs(dose.g - typed) < 0.05f
    }
}

/** A remote's change of the one shot of the hub's recipe, on its way or waiting for the hub's snapshot. */
data class ShotStepEdit(
    val runId: String, val stepId: String, val set: RelayShotStepSet, val generation: Long, val answered: Boolean = false,
    /** The dose set before this yield, not yet shown by the hub either. */
    val dose: ShotStepEdit? = null,
) {
    /** The hub's shot with this edit's own number; what follows from it, and the words, are the hub's to say. */
    fun over(hubs: RecipeShotView): RecipeShotView {
        val shot = dose?.over(hubs) ?: hubs
        val to = when (set) {
            is RelayShotStepSet.Dose -> set.tenthsG?.let { shot.copy(doseG = it.toInt() / 10f, from = CupDoseFrom.Typed) }
            is RelayShotStepSet.Yield -> set.tenthsG?.let { t -> (t.toInt() / 10f).let { shot.copy(yieldG = it, yieldTarget = YieldTarget.Grams(it)) } }
            is RelayShotStepSet.Ratio -> shot.copy(yieldTarget = YieldTarget.Ratio(set.hundredths.toInt() / 100f))
            is RelayShotStepSet.KeepYield, RelayShotStepSet.Reset -> null
        } ?: shot
        return to.copy(line = null, yieldAction = null, backLabel = null)
    }

    /** [shot], the hub's, has it. A clear, and Keep or Scale, show no number to tell by. */
    fun shownBy(shot: RecipeShotView): Boolean {
        if (dose?.shownBy(shot) == false) return false
        fun same(a: Float, b: Float, within: Float) = kotlin.math.abs(a - b) < within
        val yieldTo = shot.yieldTarget
        return when (set) {
            is RelayShotStepSet.Dose -> set.tenthsG?.let { shot.from != CupDoseFrom.Scale && same(shot.doseG, it.toInt() / 10f, 0.05f) } ?: answered
            is RelayShotStepSet.Yield -> set.tenthsG?.let { yieldTo is YieldTarget.Grams && same(yieldTo.value, it.toInt() / 10f, 0.05f) } ?: answered
            is RelayShotStepSet.Ratio -> yieldTo is YieldTarget.Ratio && same(yieldTo.value, set.hundredths.toInt() / 100f, 0.005f)
            is RelayShotStepSet.KeepYield, RelayShotStepSet.Reset -> answered
        }
    }
}

/** Whether this snapshot carries [setting]'s value. A v4 hub sends every
 *  snapshot setting except the machine registers it may not have read yet
 *  (or that this machine doesn't have): those are known only when not null. */
fun ConfigSnapshot.carries(setting: Setting): Boolean = when (setting) {
    Setting.HEATER_VOLTAGE -> heaterVoltage != null
    Setting.FLOW_MULTIPLIER -> flowMultiplier != null
    Setting.CUP_WARMER_TEMP -> cupWarmerTempC != null
    // The hot-water dose fields are nullable: unknown until a hub sends them.
    Setting.QC_HOT_WATER_MODE -> qcHotWaterMode != null
    Setting.QC_HOT_WATER_TIME -> qcHotWaterTimeS != null
    Setting.QC_HOT_WATER_TIME_NO_LIMIT -> qcHotWaterTimeNoLimit != null
    Setting.QC_HOT_WATER_RATIO -> qcHotWaterRatio != null
    // Unknown from a hub before #678, never read as "Off".
    Setting.MACHINE_SCHEDULE -> machineSchedule != null
    // For the rest a null value (no profile, no bean, no override) means "none".
    else -> setting.mirroredVia == MirrorSource.SNAPSHOT
}

/**
 * Whether this snapshot already shows [cmd]'s effect, for the cup's hold
 * (#915): an `AdjustCup`'s values in its changes, or a `ResetCup`'s field (or
 * every field) gone from them. Any other edit counts as carried, as before.
 */
fun ConfigSnapshot.showsEdit(cmd: MachineCommand.Config): Boolean {
    val changes = cup?.changes
    fun same(want: Float?, have: Float?) = want == null || (have != null && kotlin.math.abs(want - have) < 0.001f)
    return when (cmd) {
        is MachineCommand.AdjustCup -> cmd.changes.let { c ->
            same(c.dose, changes?.dose) && same(c.yield, changes?.yield) && same(c.brewTemp, changes?.brewTemp) &&
                same(c.preinf, changes?.preinf) && same(c.ratio, changes?.ratio)
        }
        is MachineCommand.ResetCup -> when (cmd.field) {
            null -> changes == null || changes == coffee.crema.core.CupChanges()
            coffee.crema.core.CupField.Dose -> changes?.dose == null
            coffee.crema.core.CupField.Yield -> changes?.yield == null
            coffee.crema.core.CupField.Ratio -> changes?.ratio == null
            coffee.crema.core.CupField.BrewTemp -> changes?.brewTemp == null
            coffee.crema.core.CupField.Preinf -> changes?.preinf == null
        }
        else -> true
    }
}
