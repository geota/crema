package coffee.crema.ui.screens

import coffee.crema.ui.fmt
import coffee.crema.settings.Setting
import coffee.crema.settings.MilkStopAnswer
import coffee.crema.ui.components.SteamProbeControls
import coffee.crema.ui.components.GateNotes
import coffee.crema.ui.components.RowGate
import coffee.crema.ui.components.gated
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import coffee.crema.ui.BrewDial
import coffee.crema.ui.BrewMode
import coffee.crema.ui.DoseGrindMode
import coffee.crema.ui.FlushMode
import coffee.crema.ui.QcBounds
import coffee.crema.ui.QcSteam
import coffee.crema.ui.SteamMode
import coffee.crema.ui.CupSteam
import coffee.crema.ui.CupSteamRow
import coffee.crema.ui.CupSteamSide
import coffee.crema.ui.rememberCupSteamSide
import coffee.crema.ui.WaterMode
import coffee.crema.ui.HotWaterHeader
import coffee.crema.ui.hotWaterStepper
import coffee.crema.ui.hotWaterSubLine
import coffee.crema.core.HotWaterDose
import coffee.crema.core.HotWaterTarget
import coffee.crema.ui.formatRatio
import coffee.crema.ui.UNKNOWN_VALUE
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.core.Bean
import coffee.crema.profiles.CremaProfile
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import coffee.crema.ui.brewlog.doseBadge
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.doseTyped
import coffee.crema.ui.components.QuickSaveNameDialog
import coffee.crema.ui.components.QuickSavePrompt
import coffee.crema.ui.components.title
import coffee.crema.core.QuickSavePlan
import coffee.crema.ui.components.fieldLabel
import coffee.crema.ui.components.savePromptOf
import coffee.crema.ui.profileNeedsName
import coffee.crema.ui.NO_QUICK_SAVE
import coffee.crema.ui.components.CremaSearchPill
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.stepperBlank
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaDotToggle
import coffee.crema.ui.components.CremaIconButton
import coffee.crema.ui.components.CremaSplitLabel
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.yieldTargetLabel
import coffee.crema.ui.components.SplitOption

/*
 * Quick Controls — the Brew header's bottom sheet, modeled on the web shell's
 * full-width docked QuickSheet (variant G — one row of six steppers):
 *  • Favorites strip — pinned profiles + favourite beans.
 *  • Six steppers, full width. Each has a header that's either a plain label or a
 *    CremaSplitLabel whose selectable options swap which value the single stepper +
 *    chip row edit (Dose|Grind, Brew temp|pre-infuse, Steam time|flow|temp, Hot
 *    water temp|volume, Flush time|temp). A 5-chip quick-select row sits under each.
 *  • Full-width toggle buttons (shot behaviour) + the chart-channel toggles.
 *
 * dose / yield / brew-temp / pre-infuse are this cup's values (#662): shown
 * from the core's resolved cup, each edit sent alone through onSetCup;
 * grind / pre-infuse / steam / water / flush are local (Android has no per-mode
 * param store yet — the chips/steppers drive the next shot's fixed params).
 */
private val niceFmt: (Double) -> String = { v -> if (v == kotlin.math.floor(v)) fmt("%.0f", v) else fmt("%.1f", v) }

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun QuickControlsSheet(
    active: CremaProfile?,
    /** The next cup as the core resolves it (#662); null until the first read. */
    cup: coffee.crema.core.ResolvedCup?,
    /** Whether a value is this cup's own change (italics, ↺, Reset). */
    fromCup: (coffee.crema.core.CupField) -> Boolean,
    /** The recipe on Brew's one shot (X91): its dose and yield, in place of [cup]'s. */
    shot: coffee.crema.ui.brewlog.QuickShot? = null,
    pinnedProfiles: List<CremaProfile>,
    favBeans: List<Bean>,
    activeProfileId: String?,
    activeBeanId: String?,
    autoTare: Boolean,
    stopOnWeight: Boolean,
    /** The Yield card's dot: the weight target is on for this profile. Null = no dot (a remote). */
    yieldTarget: Boolean?,
    steamEco: Boolean,
    preFlush: Boolean,
    steamPurge: Boolean,
    channels: Set<String>,
    // Persisted QC steam / hot-water / flush values (issue 14). These stick
    // across opens and drive the machine on change (steam temp/time + hot-water
    // temp/vol via RMW; steam flow + flush temp/time standalone).
    qcSteamTimeS: Double,
    qcSteamFlowMlS: Double,
    qcSteamTempC: Double,
    qcHotWaterTempC: Double,
    /** The hot-water dose (Time · ml · Ratio) and the core's resolved target
     *  for its readout (the hub's on a remote); the units it reads in. */
    hotWaterDose: HotWaterDose,
    hotWaterTarget: HotWaterTarget?,
    weightUnit: String,
    volumeUnit: String,
    qcFlushTimeS: Double,
    qcFlushTempC: Double,
    onSelectProfile: (String) -> Unit,
    onSelectBean: (String) -> Unit,
    /** The pick lock's note while a shot or guided brew holds the profile
     *  (#650): the profile chips are off. Null = they pick. */
    profileLock: String?,
    /** Set (a value) or clear (null, ↺) one of this cup's values. */
    onSetCup: (coffee.crema.core.CupField, Double?) -> Unit,
    /** Reset all of this cup's changes. */
    onResetCup: () -> Unit,
    /** The Yield card's `g | 1:x` toggle (#662): this cup's mode, in the core. */
    onYieldMode: (coffee.crema.core.YieldMode) -> Unit = {},
    /** What Quick Controls' Save would write ([quickSavePlan]). */
    quickSave: QuickSavePlan = NO_QUICK_SAVE,
    /** Run the Save: a copy's name and the prompt that asked it (null: none needed). */
    onQuickSave: (copyName: String?, asked: QuickSavePrompt?) -> Unit = { _, _ -> },
    /** "Save to profile instead…" of an armed recipe (#1390). */
    onSaveToProfile: () -> Unit = {},
    onAutoTare: (Boolean) -> Unit,
    onStopOnWeight: (Boolean) -> Unit,
    onYieldTarget: (Boolean) -> Unit,
    onSteamEco: (Boolean) -> Unit,
    onPreFlush: (Boolean) -> Unit,
    onSteamPurge: (Boolean) -> Unit,
    /** The Steam card's milk line, under its chips (#848). */
    /** The milk probe's part in the Steam stepper (#857); null with none. */
    probe: SteamProbeControls? = null,
    /** The lines under the Steam stepper: it shows the time (or Stop at), and "Change" was tapped. */
    steamLine: @Composable ColumnScope.(time: Boolean, changing: Boolean, onChange: () -> Unit) -> Unit = { _, _, _ -> },
    /** The recipe's Steam step this card sets for the cup (#1207), in place of the own steam time. */
    cupSteam: CupSteam? = null,
    onCupSteam: (coffee.crema.core.RelaySteamStepSet?) -> Unit = {},
    onSteamTime: (Double) -> Unit,
    onSteamFlow: (Double) -> Unit,
    onSteamTemp: (Double) -> Unit,
    onHotWaterTemp: (Double) -> Unit,
    onHotWaterDose: (HotWaterDose) -> Unit,
    onFlushTime: (Double) -> Unit,
    onFlushTemp: (Double) -> Unit,
    /** Brew's grind from the core (#488 round 2): the stepper's value (blank
     *  when not set, the first + or − then goes to the middle of the scale on
     *  its step), the active grinder's scale, the bag's saved grind (its chip
     *  gets a copper ring) and "● Bag 4.2" while the grind differs. */
    grindView: coffee.crema.core.BrewGrindView,
    onGrind: (Double) -> Unit,
    /** A typed text grind ("2.1.3"), Brew's grind as typed (#28). */
    onGrindText: (String) -> Unit = {},
    /** What a scale adds to the Dose stepper (#665): badge, line, action. */
    doseLine: coffee.crema.ui.DoseStepperLine = coffee.crema.ui.DoseStepperLine(null, null),
    onDoseAction: (coffee.crema.ui.DoseStepperAction) -> Unit = {},
    /** A bag pick's grinder apply (GW3): its note and Undo, on either side. */
    grinderApplyNote: coffee.crema.ui.GrinderApplyNote? = null,
    onUndoGrinderApply: () -> Unit = {},
    unsavedGrindExplanation: String? = null,
    onToggleChannel: (String, Boolean) -> Unit,
    onDismiss: () -> Unit,
    /** Each machine or session control's gate (spec §7.6): on a remote the
     *  steam, hot-water and flush steppers are read-only. */
    gate: (Setting) -> RowGate = { RowGate.Open },
    /** The active profile's brew-temperature dial from the core (range, the
     *  profile's own brew temp, its pre-infusion seconds); null = none. */
    brewDial: BrewDial? = null,
) {
    // The next cup as the core resolves it (#662): this cup's changes over the
    // profile's own (its brew temp as the core anchors it), or Settings ›
    // Brew defaults with none. No fallback of the sheet's own.
    val dose = shot?.dose ?: cup?.dose?.value?.toDouble() ?: active?.dose?.toDouble() ?: 0.0
    val yieldOut = shot?.yieldG ?: cup?.yieldG?.value?.toDouble() ?: active?.yieldOut?.toDouble() ?: 0.0
    val brewTemp = cup?.brewTemp?.value?.toDouble() ?: brewDial?.anchor ?: active?.brewTemp?.toDouble() ?: 0.0
    val preinf = cup?.preinf?.value?.toDouble() ?: brewDial?.preinfS ?: (active?.preinfuseSeconds?.toDouble() ?: 0.0)
    val hasCupChanges = coffee.crema.core.CupField.entries.any(fromCup)
    // Grind: Brew's grind (issue 15), blank when not set (#488 round 2).
    val grind = grindView.dial ?: grindView.startFromBlank
    val grindScale = grindView.scale
    val savedGrind = coffee.crema.beans.grindNumber(grindView.saved)
    val unsavedGrind = grindView.marker
    val grindChips = remember(grindScale, grindView.value) { coffee.crema.beans.grindChips(grindScale, grindView.value).map { it.value } }

    var savePrompt by remember { mutableStateOf<QuickSavePrompt?>(null) }
    // Per-stepper mode — which sub-value each combined stepper edits (local view state).
    var doseGrindMode by remember { mutableStateOf(DoseGrindMode.Dose) }
    var brewMode by remember { mutableStateOf(BrewMode.Temp) }
    // Steam / water / flush *values* are persisted props (issue 14); only which
    // sub-value each stepper edits ("mode") is local view state.
    var steamMode by remember { mutableStateOf(SteamMode.Time) }
    // "Change" was tapped: the stepper shows the number the milk probe isn't using (#857).
    var changing by remember { mutableStateOf(false) }
    val steamSide = rememberCupSteamSide(cupSteam)
    val steamCell = cupSteam?.takeIf { steamMode == SteamMode.Time }?.let(steamSide::cell)
    val stopAt = probe?.takeIf { steamMode == SteamMode.Time && steamCell?.milk != true && it.stopAt(changing) }
    var waterMode by remember { mutableStateOf(WaterMode.Amount) }
    var flushMode by remember { mutableStateOf(FlushMode.Time) }
    val steamGate = cupSteam?.gate?.takeIf { steamMode == SteamMode.Time } ?: gate(when (steamMode) { SteamMode.Flow -> Setting.QC_STEAM_FLOW; SteamMode.Temp -> Setting.QC_STEAM_TEMP; SteamMode.Time -> Setting.QC_STEAM_TIME })
    // The card's note: the temperature, or the dose (its mode stands for it).
    val waterGate = gate(if (waterMode == WaterMode.Temp) Setting.QC_HOT_WATER_TEMP else Setting.QC_HOT_WATER_MODE)
    val flushGate = gate(if (flushMode == FlushMode.Time) Setting.QC_FLUSH_TIME else Setting.QC_FLUSH_TEMP)
    val cupGate = gate(Setting.BREW_PARAMS)
    val brewGate = shot?.brewGate ?: cupGate
    val doseGrindGate = if (doseGrindMode == DoseGrindMode.Dose) cupGate else gate(Setting.QC_GRIND)

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        // Open fully expanded — the footer toggles sit below a half-height fold.
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        sheetMaxWidth = 1400.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 24.dp)
                .padding(bottom = 32.dp)
                .testTag("quick-controls"),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            // ── Header ───────────────────────────────────────────────────────
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column {
                    Text("Quick Controls", style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.onSurface)
                    Text(
                        if (shot != null) "Tweaks apply to this cup — your saved recipe is never changed." else "Tweaks apply to the next shot — your saved profile is never changed.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    // Save writes each changed part to its owner (review
                    // 2026-11-21 F1): the grind to the bag, the recipe dials
                    // to a custom profile in place or, for a built-in, to a
                    // named copy. Shown with no profile too (the grind alone).
                    if (quickSave.offersSaveAsNew) {
                        CremaButton(
                            onClick = { savePrompt = QuickSavePrompt.AsNew },
                            variant = CremaButtonVariant.Text,
                            label = "Save as new…",
                        )
                    }
                    if (quickSave.offersSaveToProfile == true) {
                        CremaButton(
                            onClick = { if (quickSave.profileNeedsName) savePrompt = QuickSavePrompt.Copy else onSaveToProfile() },
                            variant = CremaButtonVariant.Text,
                            label = "Save to profile instead…",
                        )
                    }
                    Box {
                        CremaButton(
                            onClick = { if (quickSave.needsName) savePrompt = savePromptOf(quickSave) else onQuickSave(null, null) },
                            variant = CremaButtonVariant.Text,
                            icon = "bookmark-simple",
                            label = quickSave.label,
                            enabled = quickSave.enabled,
                        )
                        // The dot: Save includes the grind (#488).
                        if (quickSave.includesGrind) coffee.crema.ui.components.SaveGrindDot(Modifier.align(Alignment.TopEnd).padding(top = 6.dp, end = 4.dp))
                    }
                    // Always visible like the web QuickSheet; enabled only once a
                    // tweak exists so it never reads as a dead control.
                    CremaButton(onClick = onResetCup, variant = CremaButtonVariant.Text, icon = "arrow-counter-clockwise", label = "Reset", enabled = hasCupChanges && cupGate.editable || cupSteam?.run { isSet && this.gate.editable } == true)
                    CremaIconButton(icon = "x", onClick = onDismiss)
                }
            }

            // ── Favorites strip ──────────────────────────────────────────────
            // Web FavoritesStrip: a type-to-filter search box ahead of the pinned
            // profiles + favourite beans chips.
            if (pinnedProfiles.isNotEmpty() || favBeans.isNotEmpty()) {
                var favQuery by remember { mutableStateOf("") }
                val shownProfiles = pinnedProfiles.filter { favQuery.isBlank() || it.name.contains(favQuery, ignoreCase = true) }
                val shownBeans = favBeans.filter { favQuery.isBlank() || it.name.contains(favQuery, ignoreCase = true) }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CremaSearchPill(
                        query = favQuery,
                        onQueryChange = { favQuery = it },
                        placeholder = if (shot != null) "Search beans" else "Search profiles + beans",
                        modifier = Modifier.width(220.dp),
                        compact = true,
                    )
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.weight(1f)) {
                        items(shownProfiles, key = { "p:${it.id}" }) { p ->
                            FilterChip(
                                modifier = Modifier.gated(gate(Setting.ACTIVE_PROFILE)),
                                selected = p.id == activeProfileId,
                                enabled = profileLock == null,
                                onClick = { onSelectProfile(p.id) },
                                label = { Text(p.name, maxLines = 1) },
                                leadingIcon = { PhIcon("coffee", sizeDp = 16) },
                            )
                        }
                        items(shownBeans, key = { "b:${it.id}" }) { b ->
                            FilterChip(
                                modifier = Modifier.gated(gate(Setting.ACTIVE_BEAN)),
                                selected = b.id == activeBeanId,
                                onClick = { onSelectBean(b.id) },
                                label = { Text(b.name, maxLines = 1) },
                                leadingIcon = { PhIcon("coffee-bean", sizeDp = 16) },
                            )
                        }
                    }
                }
            }

            // ── Six steppers. One row on a wide tablet (10"); wraps to 3-per-row
            //    on a 7" landscape and 2-per-row on 7" portrait / phone, so each
            //    stepper keeps enough width for its split-label header + chips. ──
            val steppers = listOf<@Composable (Modifier) -> Unit>(
                // 1 — Dose | Grind (no prefix). In Dose, a scale's badge and
                // the line under it (#665).
                { m ->
                  Column(m, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    CremaStepper(
                        modifier = Modifier.fillMaxWidth(),
                        value = if (doseGrindMode == DoseGrindMode.Dose) dose else grind,
                        unit = if (doseGrindMode == DoseGrindMode.Dose) "g" else grindScale.unit.takeIf { it.isNotBlank() },
                        // Grind: the active grinder's scale (#488); a typed value outside it is kept.
                        min = if (doseGrindMode == DoseGrindMode.Dose) shot?.view?.minG?.toDouble() ?: QcBounds.DOSE_MIN_G else minOf(grindScale.min, grindScale.max).toDouble(),
                        max = if (doseGrindMode == DoseGrindMode.Dose) shot?.view?.maxG?.toDouble() ?: QcBounds.DOSE_MAX_G else maxOf(grindScale.min, grindScale.max).toDouble(),
                        step = if (doseGrindMode == DoseGrindMode.Dose) shot?.view?.stepG?.toDouble() ?: 0.1 else grindScale.step.toDouble().takeIf { it.isFinite() && it > 0 } ?: 0.1,
                        fmt = if (doseGrindMode == DoseGrindMode.Dose) niceFmt else ({ v -> coffee.crema.beans.grindText(v, grindScale) }),
                        chips = if (doseGrindMode == DoseGrindMode.Dose) listOf(16.0, 17.0, 18.0, 19.0, 20.0) else grindChips.takeIf { it.isNotEmpty() },
                        chipRing = if (doseGrindMode == DoseGrindMode.Grind && savedGrind != null) { c -> kotlin.math.abs(c - savedGrind) < 1e-6 } else null,
                        clampTyped = doseGrindMode == DoseGrindMode.Dose,
                        blank = if (doseGrindMode == DoseGrindMode.Grind) grindView.stepperBlank() else null,
                        parse = if (doseGrindMode == DoseGrindMode.Grind) ({ t: String -> coffee.crema.beans.grindNumber(t) }) else null,
                        fullKeyboard = doseGrindMode == DoseGrindMode.Grind && coffee.crema.beans.grindFullKeyboard(grindScale),
                        onChange = { if (doseGrindMode == DoseGrindMode.Dose) onSetCup(coffee.crema.core.CupField.Dose, it) else onGrind(it) },
                        onText = if (doseGrindMode == DoseGrindMode.Grind) onGrindText else null,
                        style = CremaStepperStyle.Boxed,
                        gate = doseGrindGate,
                        changed = doseGrindMode == DoseGrindMode.Dose && shot?.view?.doseTyped == true,
                        valueLabel = shot?.view?.doseLabel.takeIf { doseGrindMode == DoseGrindMode.Dose },
                        editKey = shot?.key,
                        header = {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Box(Modifier.weight(1f)) {
                                    CremaSplitLabel(prefix = "", options = listOf(SplitOption("dose", "Dose"), SplitOption("grind", "Grind")), value = doseGrindMode.value, onChange = { doseGrindMode = DoseGrindMode.of(it) })
                                }
                                // "● Bag 4.2" where Yield shows 1:2, while the grind differs from the bag's.
                                if (unsavedGrind != null) coffee.crema.ui.components.UnsavedGrindMarker(unsavedGrind, unsavedGrindExplanation)
                                if (doseGrindMode == DoseGrindMode.Dose) (if (shot != null) doseBadge(shot.view.from) else doseLine.badge)?.let { coffee.crema.ui.components.DoseStepperBadge(it) }
                            }
                        },
                    )
                    if (doseGrindMode == DoseGrindMode.Dose) coffee.crema.ui.components.DoseStepperFooter(doseLine, onDoseAction)
                    coffee.crema.ui.components.GrinderApplyFooter(grinderApplyNote, onUndoGrinderApply)
                  }
                },
                // 2 — Yield (+ live ratio). The dot turns this profile's weight
                // target off and on, as on the web; Stop on weight below is the
                // setting. Either one off greys the value.
                { m ->
                    YieldStepper(
                        dose, yieldOut, ratio = if (shot != null) shot.ratio else (cup?.yieldTarget as? coffee.crema.core.YieldTarget.Ratio)?.value?.toDouble(),
                        // A recipe's yield is more than where the shot stops: its hot water goes by it.
                        modifier = m, enabled = shot != null || stopOnWeight && yieldTarget != false, gate = cupGate,
                        changed = shot?.view?.yieldChanged == true, editKey = shot?.key, modeEnabled = shot?.modeEnabled != false,
                        dot = { if (yieldTarget != null) CremaDotToggle(yieldTarget, { onYieldTarget(!yieldTarget) }, label = yieldTargetLabel(yieldTarget)) },
                        onSet = onSetCup, onMode = onYieldMode,
                    )
                },
                // 3 — Brew temp | pre-infuse. The temperature is absolute, inside the
                // core's range for the profile (every step shifts with it); off the
                // profile's own value it says how far, with a Reset.
                { m ->
                    val tempMin = brewDial?.min ?: QcBounds.BREW_TEMP_MIN_C
                    val tempMax = brewDial?.max ?: QcBounds.BREW_TEMP_MAX_C
                    // The core's pre-infusion range holds the profile's own value;
                    // a profile with no pre-infusion step has nothing to adjust.
                    val preinfMax = brewDial?.preinfMax ?: QcBounds.PREINF_MAX_S
                    val preinfOff = brewMode == BrewMode.Preinf && brewDial?.preinfAdjustable == false
                    Column(m) {
                        CremaStepper(
                            modifier = Modifier.fillMaxWidth(),
                            value = if (brewMode == BrewMode.Temp) brewTemp else preinf,
                            unit = if (brewMode == BrewMode.Temp) "°C" else "s",
                            min = if (brewMode == BrewMode.Temp) tempMin else QcBounds.PREINF_MIN_S,
                            max = if (brewMode == BrewMode.Temp) tempMax else preinfMax,
                            step = if (brewMode == BrewMode.Temp) 0.5 else 1.0,
                            fmt = niceFmt,
                            enabled = !preinfOff,
                            chips = if (brewMode == BrewMode.Temp) listOf(88.0, 91.0, 93.0, 95.0, 97.0).filter { it in tempMin..tempMax } else listOf(0.0, 4.0, 8.0, 12.0, 16.0).filter { it <= preinfMax },
                            onChange = { if (brewMode == BrewMode.Temp) onSetCup(coffee.crema.core.CupField.BrewTemp, it) else onSetCup(coffee.crema.core.CupField.Preinf, it) },
                            style = CremaStepperStyle.Boxed,
                            gate = brewGate,
                            editKey = shot?.key,
                            header = {
                                CremaSplitLabel(prefix = "Brew", options = listOf(SplitOption("temp", "Temp"), SplitOption("preinf", "Pre-infuse")), value = brewMode.value, onChange = { brewMode = BrewMode.of(it) })
                            },
                        )
                        if (preinfOff) PreinfusionNotAdjustableNote()
                        val offset = if (brewMode == BrewMode.Temp && fromCup(coffee.crema.core.CupField.BrewTemp)) brewDial?.offsetLabel(brewTemp) else null
                        if (offset != null && brewDial != null) {
                            BrewTempOffsetRow(offset, enabled = brewGate.editable) {
                                onSetCup(coffee.crema.core.CupField.BrewTemp, null)
                            }
                        }
                    }
                },
                // 4 — Steam time | flow | temp.
                { m ->
                    Column(m, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    CremaStepper(
                        value = stopAt?.stopAtC?.toDouble() ?: steamCell?.value ?: when (steamMode) { SteamMode.Flow -> qcSteamFlowMlS; SteamMode.Temp -> qcSteamTempC; SteamMode.Time -> qcSteamTimeS },
                        editKey = listOf(steamMode, stopAt != null, cupSteam?.runId, cupSteam?.step?.stepId),
                        unit = if (stopAt != null) "°C" else steamCell?.unit ?: when (steamMode) { SteamMode.Flow -> "ml/s"; SteamMode.Temp -> "°C"; SteamMode.Time -> "s" },
                        min = if (stopAt != null) MilkStopAnswer.LEAST_C.toDouble() else steamCell?.min ?: when (steamMode) { SteamMode.Flow -> QcSteam.MIN_FLOW_ML_S; SteamMode.Temp -> QcSteam.MIN_TEMP_C; SteamMode.Time -> QcSteam.MIN_TIME_S },
                        max = if (stopAt != null) MilkStopAnswer.MOST_C.toDouble() else steamCell?.max ?: when (steamMode) { SteamMode.Flow -> QcSteam.MAX_FLOW_ML_S; SteamMode.Temp -> QcSteam.MAX_TEMP_C; SteamMode.Time -> QcSteam.MAX_TIME_S },
                        step = steamCell?.step?.takeIf { stopAt == null } ?: when (steamMode) { SteamMode.Flow -> 0.1; SteamMode.Temp -> 0.5; SteamMode.Time -> 1.0 },
                        fmt = niceFmt,
                        chips = if (stopAt != null) SteamProbeControls.PRESETS else steamCell?.chips ?: when (steamMode) { SteamMode.Flow -> listOf(0.6, 0.9, 1.2, 1.6, 2.0); SteamMode.Temp -> listOf(140.0, 145.0, 148.0, 150.0, 155.0); SteamMode.Time -> listOf(5.0, 10.0, 15.0, 20.0, 30.0) },
                        onChange = { if (stopAt != null) stopAt.onStopAt(it.toFloat()) else if (steamCell != null) onCupSteam(steamCell.set(it)) else when (steamMode) { SteamMode.Flow -> onSteamFlow(it); SteamMode.Temp -> onSteamTemp(it); SteamMode.Time -> onSteamTime(it) } },
                        style = CremaStepperStyle.Boxed,
                        // Steam temp 0 = heater off (DE1 firmware snaps <135 → 0). The dot on
                        // the Steam label arms/disarms it and greys the bar; the 135 floor
                        // keeps the user out of the silent 120–134 snap-to-off band.
                        enabled = !(steamMode == SteamMode.Temp && qcSteamTempC <= 0.0),
                        gate = steamGate,
                        header = {
                            CremaSplitLabel(
                                prefix = if (steamSide.hasMilk) "" else "Steam",
                                // "Stop at" and "Milk" leave the word no room; "Milk" beside the dot, not even the icon.
                                icon = "cloud".takeIf { stopAt != null || steamSide.hasMilk }.takeUnless { steamSide.hasMilk && probe != null },
                                options = listOfNotNull(SplitOption(CupSteamSide.MILK, "Milk").takeIf { steamSide.hasMilk }, SplitOption("time", if (stopAt == null) "Time" else if (steamSide.hasMilk) "Stop" else "Stop at"), SplitOption("flow", "Flow"), SplitOption("temp", "Temp")),
                                value = if (steamCell?.milk == true) CupSteamSide.MILK else steamMode.value, onChange = { steamSide.tap(it); steamMode = SteamMode.of(it); changing = false },
                                dot = steamMode == SteamMode.Temp || steamMode == SteamMode.Time && probe != null,
                                dotOn = if (steamMode == SteamMode.Temp) qcSteamTempC > 0 else probe?.allowed == true,
                                onDot = {
                                    if (steamMode == SteamMode.Temp) onSteamTemp(if (qcSteamTempC > 0) 0.0 else QcSteam.DEFAULT_TEMP_C) else probe?.run { onAllow(!allowed) }
                                    changing = false
                                },
                                dotGate = if (steamMode == SteamMode.Temp) gate(Setting.QC_STEAM_TEMP) else gate(Setting.QC_STEAM_TIME),
                            )
                        },
                    )
                    if (cupSteam != null && steamCell != null) CupSteamRow(cupSteam, weightUnit) { onCupSteam(null) }
                    steamLine(steamMode == SteamMode.Time && steamCell?.milk != true, changing) { changing = !changing }
                    }
                },
                // 5 — Hot water: temp | ‹mode› ▾ (spec §2.7). The mode lives in
                // the label (a menu), the amount in the stepper's secondary line,
                // so the card keeps its siblings' footprint in every mode.
                { m ->
                    val waterHeader: @Composable () -> Unit = {
                        HotWaterHeader(
                            waterMode = waterMode,
                            onWaterMode = { waterMode = it },
                            mode = hotWaterDose.mode,
                            onMode = { onHotWaterDose(hotWaterDose.copy(mode = it)) },
                            gate = gate(Setting.QC_HOT_WATER_MODE),
                        )
                    }
                    if (waterMode == WaterMode.Temp) {
                        CremaStepper(
                            modifier = m,
                            value = qcHotWaterTempC,
                            unit = "°C",
                            min = QcBounds.WATER_TEMP_MIN_C,
                            max = QcBounds.WATER_TEMP_MAX_C,
                            step = 1.0,
                            fmt = niceFmt,
                            chips = listOf(60.0, 75.0, 85.0, 92.0, 96.0),
                            onChange = onHotWaterTemp,
                            style = CremaStepperStyle.Boxed,
                            gate = waterGate,
                            header = waterHeader,
                        )
                    } else {
                        val hw = hotWaterStepper(hotWaterDose, onHotWaterDose)
                        // Six to a row (~181 dp) gets the short form; a wider card
                        // the full sentence (web switches at 260 px).
                        BoxWithConstraints(m) {
                            CremaStepper(
                                value = hw.value,
                                unit = hw.unit,
                                min = hw.min,
                                max = hw.max,
                                step = hw.step,
                                fmt = hw.fmt,
                                chips = hw.chips,
                                chipFmt = hw.chipFmt,
                                chipActive = hw.chipActive,
                                extraChip = hw.extraChip,
                                onChange = hw.onChange,
                                style = CremaStepperStyle.Boxed,
                                gate = gate(hw.setting),
                                header = waterHeader,
                                sub = hotWaterSubLine(hotWaterTarget, weightUnit, volumeUnit, hotWaterDose.ratio, long = maxWidth >= 260.dp),
                            )
                        }
                    }
                },
                // 6 — Flush time | temp.
                { m ->
                    CremaStepper(
                        modifier = m,
                        value = if (flushMode == FlushMode.Time) qcFlushTimeS else qcFlushTempC,
                        unit = if (flushMode == FlushMode.Time) "s" else "°C",
                        min = if (flushMode == FlushMode.Time) QcBounds.FLUSH_TIME_MIN_S else QcBounds.FLUSH_TEMP_MIN_C,
                        max = if (flushMode == FlushMode.Time) QcBounds.FLUSH_TIME_MAX_S else QcBounds.FLUSH_TEMP_MAX_C,
                        step = if (flushMode == FlushMode.Time) 1.0 else 0.5,
                        fmt = niceFmt,
                        chips = if (flushMode == FlushMode.Time) listOf(2.0, 4.0, 6.0, 8.0, 10.0) else listOf(88.0, 92.0, 95.0, 97.0, 99.0),
                        onChange = { if (flushMode == FlushMode.Time) onFlushTime(it) else onFlushTemp(it) },
                        style = CremaStepperStyle.Boxed,
                        gate = flushGate,
                        header = {
                            CremaSplitLabel(prefix = "Flush", options = listOf(SplitOption("time", "Time"), SplitOption("temp", "Temp")), value = flushMode.value, onChange = { flushMode = FlushMode.of(it) })
                        },
                    )
                },
            ).filterIndexed { i, _ ->
                // For a recipe's shot, Steam only with a Steam step to set, and no Hot water: its ratio goes by the profile's shot.
                shot == null || i != 4 && (i != 3 || cupSteam != null)
            }
            BoxWithConstraints(Modifier.fillMaxWidth().padding(top = 4.dp)) {
                val perRow = when {
                    maxWidth >= 190.dp * steppers.size -> steppers.size   // 10" tablet: a single row
                    maxWidth >= 600.dp && steppers.size != 4 -> 3         // 7" landscape: two rows of three
                    else -> 2                                             // 7" portrait / phone: rows of two
                }
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    steppers.chunked(perRow).forEach { rowItems ->
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            rowItems.forEach { it(Modifier.weight(1f)) }
                        }
                    }
                    shot?.Follows(stacked = false)
                    GateNotes(listOfNotNull("Dose and grind" to doseGrindGate, ("Yield" to cupGate).takeIf { shot?.brewGate != null }, "Brew" to brewGate, ("Steam" to steamGate).takeIf { shot == null || cupSteam != null }, ("Hot water" to waterGate).takeIf { shot == null }, "Flush" to flushGate))
                }
            }

            // ── Footer — Chart channel toggles (left) and Shot-behaviour toggles
            //    (right), both small mini-toggles, split by a vertical divider. ──
            val tel = CremaTheme.telemetry
            val groups = listOf(
                ChannelGroup("gauge", tel.pressure, "pressure" to "Pressure", "resistance" to "Resistance"),
                ChannelGroup("drop", tel.flow, "flow" to "Flow", "dispensedVolume" to "Volume"),
                ChannelGroup("thermometer", tel.temp, "headTemp" to "Coffee", "mixTemp" to "Water"),
                ChannelGroup("scales", tel.weight, "weight" to "Weight", "weightFlow" to "Flow"),
            )
            // Chart channels + Shot behaviour, all on one line, divided in the
            // middle (scrolls horizontally only if it can't quite fit).
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(top = 8.dp),
                verticalAlignment = Alignment.Top,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Eyebrow("Chart")
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(11.dp)) {
                        groups.forEach { g ->
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                PhIcon(g.icon, sizeDp = 14, tint = g.color)
                                QcMiniToggle(g.primary.second, g.primary.first in channels, { onToggleChannel(g.primary.first, it) }, g.color)
                                QcMiniToggle(g.secondary.second, g.secondary.first in channels, { onToggleChannel(g.secondary.first, it) }, g.color)
                            }
                        }
                    }
                }
                Box(Modifier.width(1.dp).height(44.dp).background(MaterialTheme.colorScheme.outlineVariant))
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Eyebrow("Behavior")
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(11.dp)) {
                        QcMiniToggle("Stop on weight", stopOnWeight, onStopOnWeight, gate = gate(Setting.STOP_ON_WEIGHT))
                        QcMiniToggle("Auto-tare", autoTare, onAutoTare, gate = gate(Setting.AUTO_TARE))
                        QcMiniToggle("Pre-flush", preFlush, onPreFlush, gate = gate(Setting.PRE_FLUSH))
                        QcMiniToggle("Steam purge", steamPurge, onSteamPurge, gate = gate(Setting.STEAM_PURGE))
                        QcMiniToggle("Steam eco", steamEco, onSteamEco, gate = gate(Setting.STEAM_ECO))
                    }
                }
            }
        }
    }

    savePrompt?.let { prompt ->
        QuickSaveNameDialog(
            title = prompt.title,
            seed = quickSave.copyNameSeed,
            label = prompt.fieldLabel,
            onSave = { name -> savePrompt = null; onQuickSave(name, prompt) },
            onDismiss = { savePrompt = null },
        )
    }
}

// A chart-strip channel group: an icon + two mini-toggles (primary/secondary).
private data class ChannelGroup(
    val icon: String,
    val color: Color,
    val primary: Pair<String, String>,   // key to label
    val secondary: Pair<String, String>,
)

// (QcStepper / QcChip / QcStepBtn removed — routed through CremaStepper with its
// header slot + quick-select chips; see CremaStepperStyle.Boxed.)

// Mini pill toggle (PWA qmini-tog) — a tiny switch + label, for the chart strip.
@Composable
private fun QcMiniToggle(label: String, on: Boolean, onToggle: (Boolean) -> Unit, onColor: Color = MaterialTheme.colorScheme.primary, gate: RowGate = RowGate.Open) {
    Row(
        Modifier.gated(gate).clip(RoundedCornerShape(999.dp)).clickable { onToggle(!on) }.padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        // An unknown value (a remote before the hub's snapshot) shows "—".
        if (gate.unknown) Text("—", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        else Box(
            Modifier.width(24.dp).height(14.dp).clip(RoundedCornerShape(999.dp))
                .background(if (on) onColor else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.15f)),
            contentAlignment = if (on) Alignment.CenterEnd else Alignment.CenterStart,
        ) {
            Box(Modifier.padding(horizontal = 2.dp).size(10.dp).clip(CircleShape).background(if (on) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant))
        }
        Text(label, style = MaterialTheme.typography.bodySmall, color = if (on) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** "+x.x °C from profile" under the brew-temperature dial, with a Reset that
 *  puts the dial back on the profile's own brew temperature. */
@Composable
internal fun BrewTempOffsetRow(label: String, enabled: Boolean, onReset: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(top = 4.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
        CremaButton(onClick = onReset, variant = CremaButtonVariant.Text, label = "Reset", enabled = enabled)
    }
}

/** Under a disabled pre-infusion dial: the profile has no pre-infusion step. */
@Composable
internal fun PreinfusionNotAdjustableNote() {
    Text(
        "This profile has no pre-infusion step, so there is nothing to adjust.",
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 4.dp),
    )
}

/**
 * This cup's yield, g | 1:x (#662): in ratio the stepper is the ratio and the
 * superscript the core's grams.
 */
@Composable
internal fun YieldStepper(
    dose: Double,
    yieldOut: Double,
    /** The yield as a ratio, when it is one. */
    ratio: Double?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    gate: RowGate = RowGate.Open,
    /** Another yield than the recipe's, for this cup. */
    changed: Boolean = false,
    dot: @Composable () -> Unit = {},
    /** Whose yield this is ([CremaStepper]). */
    editKey: Any? = null,
    /** Whether g | 1:x can be switched now. */
    modeEnabled: Boolean = true,
    onSet: (coffee.crema.core.CupField, Double) -> Unit,
    onMode: (coffee.crema.core.YieldMode) -> Unit,
) = CremaStepper(
    modifier = modifier,
    value = ratio ?: yieldOut,
    unit = if (ratio != null) "" else "g",
    // Widened to hold the cup's own value: one step from a
    // filter's 255 g or 1:17 is a step, never the top (X15).
    min = minOf(if (ratio != null) QcBounds.RATIO_MIN else QcBounds.YIELD_MIN_G, ratio ?: yieldOut),
    max = maxOf(if (ratio != null) QcBounds.RATIO_MAX else QcBounds.YIELD_MAX_G, ratio ?: yieldOut),
    step = if (ratio != null) 0.1 else 0.5,
    fmt = if (ratio != null) ({ "1:" + fmt("%.1f", it) }) else niceFmt,
    chips = if (ratio != null) listOf(1.5, 2.0, 2.5, 3.0) else listOf(28.0, 32.0, 36.0, 40.0, 45.0),
    enabled = enabled,
    onChange = { onSet(if (ratio != null) coffee.crema.core.CupField.Ratio else coffee.crema.core.CupField.Yield, it) },
    style = CremaStepperStyle.Boxed,
    gate = gate,
    changed = changed,
    editKey = editKey,
    header = {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
            dot()
            Row(Modifier.weight(1f).gated(if (modeEnabled) RowGate.Open else RowGate(editable = false))) {
                CremaSplitLabel(
                    prefix = "Yield",
                    options = listOf(SplitOption("grams", "g"), SplitOption("ratio", "1:x")),
                    value = if (ratio != null) "ratio" else "grams",
                    onChange = { onMode(if (it == "ratio") coffee.crema.core.YieldMode.Ratio else coffee.crema.core.YieldMode.Grams) },
                )
            }
            Text(
                when {
                    gate.unknown -> UNKNOWN_VALUE
                    ratio != null -> "= ${niceFmt(yieldOut)} g"
                    else -> formatRatio(dose, yieldOut)
                },
                style = MaterialTheme.typography.labelSmall.copy(fontFamily = JetBrainsMono),
                color = MaterialTheme.colorScheme.primary,
            )
        }
    },
)
