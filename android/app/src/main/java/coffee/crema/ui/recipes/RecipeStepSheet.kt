package coffee.crema.ui.recipes

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.core.DeviceRole
import coffee.crema.core.ManualKind
import coffee.crema.core.RecipeEditOp
import coffee.crema.core.RecipeEditOpSetStepFieldInner
import coffee.crema.core.RecipeEditOpSetStepLabelInner
import coffee.crema.core.RecipeEditorView
import coffee.crema.core.ShotProfile
import coffee.crema.core.StepAdvance
import coffee.crema.core.StepDetail
import coffee.crema.core.StepField
import coffee.crema.core.StepFieldAdvanceInner
import coffee.crema.core.StepFieldBodyInner
import coffee.crema.core.StepFieldDurationSInner
import coffee.crema.core.StepFieldHandKindInner
import coffee.crema.core.StepFieldPreinfSInner
import coffee.crema.core.StepFieldPrepInner
import coffee.crema.core.StepFieldProfileInner
import coffee.crema.core.StepFieldShotDoseGInner
import coffee.crema.core.StepFieldShotYieldInner
import coffee.crema.core.StepFieldTargetInner
import coffee.crema.core.StepFieldTempOffsetCInner
import coffee.crema.core.StepFieldVesselIdInner
import coffee.crema.core.StepFieldWaterAmountInner
import coffee.crema.core.StepFieldWaterTempCInner
import coffee.crema.core.StepView
import coffee.crema.core.Target
import coffee.crema.core.TargetMode
import coffee.crema.core.WaterMode
import coffee.crema.core.YieldTarget
import coffee.crema.profiles.subline
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaSegmentedButton
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.CremaTextField
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.SegOption
import coffee.crema.ui.fmt
import coffee.crema.ui.CoreBounds
import coffee.crema.ui.hi
import coffee.crema.ui.inc
import coffee.crema.ui.lo

/*
 * A step's sheet (recipes-unified §6.2). A hand step: Kind, Say, Target (Add
 * or Total, grams), Time, Ends (on the target or the timer, or a tap) and
 * More (words for a follower). A Shot: its profile, dose, yield, temperature
 * offset and pre-infusion; unset follows the profile. Water: grams or × shot,
 * and its temperature. Steam: its milk and time ([SteamStepRows]). Every row is a `SetStepField` op; a step this build
 * can't read only moves or goes (its row's ⋯).
 *
 * A Shot's Profile opens the profile chooser ([ProfileChooser]) in the sheet's
 * place, with a back arrow; on a wide screen the sheet widens for its preview.
 * A Steam step's Jug opens the same way ([JugChooser]). A read-only recipe's
 * Profile or Jug doesn't open.
 */

@Composable
internal fun StepSheet(vm: MainViewModel, view: RecipeEditorView, step: StepView, onClose: () -> Unit) {
    val edits = vm.recipeDocEdits
    val ro = view.readOnly
    fun field(f: StepField) = edits.apply(RecipeEditOp.SetStepField(RecipeEditOpSetStepFieldInner(step.id, f)))
    var choosing by rememberSaveable(step.id) { mutableStateOf(false) }
    val shot = (step.detail as? StepDetail.Shot)?.content
    val steam = (step.detail as? StepDetail.Steam)?.content
    val screen = LocalConfiguration.current
    val wide = screen.screenWidthDp >= 840
    // Back (or a tap outside) leaves the chooser first, then the sheet.
    Dialog(
        onDismissRequest = { if (choosing) choosing = false else onClose() },
        // A phone's sheets are full-width bottom sheets (as web's); a tablet's are centred cards.
        properties = DialogProperties(usePlatformDefaultWidth = wide && !(choosing && shot != null)),
    ) {
        if (choosing && shot != null && !ro) {
            val ui by vm.ui.collectAsStateWithLifecycle()
            // A tablet's chooser is a centred two-pane card; a phone's is a
            // full-width bottom sheet (as web's), with the scrim above it
            // backing out to the step (the Surface keeps its own taps).
            Box(
                // A tap gesture, not a clickable, so the sheet's rows keep their own semantics.
                Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { choosing = false } },
                contentAlignment = if (wide) Alignment.Center else Alignment.BottomCenter,
            ) {
                Surface(
                    shape = if (wide) RoundedCornerShape(20.dp) else RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
                    color = MaterialTheme.colorScheme.surface,
                    modifier = Modifier
                        .then(if (wide) Modifier.widthIn(max = 920.dp).padding(horizontal = 24.dp) else Modifier.fillMaxWidth())
                        .height(if (wide) (screen.screenHeightDp * 0.85f).dp.coerceAtMost(760.dp) else (screen.screenHeightDp * 0.85f).dp)
                        .testTag("recipe-doc-step-sheet"),
                ) {
                    Column(Modifier.padding(start = 12.dp, end = 12.dp, top = 12.dp, bottom = 16.dp)) {
                        ChooserHead(step, "Choose a profile", onBack = { choosing = false }, onClose = onClose)
                        ProfileChooser(
                            profiles = ui.profiles,
                            hiddenIds = ui.hiddenProfileIds,
                            lastUsed = ui.profileLastUsed,
                            selectedId = shot.profileId,
                            wide = wide,
                            onChoose = { p ->
                                field(StepField.Profile(StepFieldProfileInner(ShotProfile(id = p.id, name = p.name, beanProfile = shot.beanProfile))))
                                choosing = false
                            },
                            modifier = Modifier.fillMaxSize().padding(horizontal = 6.dp),
                        )
                    }
                }
            }
            return@Dialog
        }
        // On a phone, a tap above the sheet closes it (as the scrim does on a tablet).
        Box(
            if (wide) Modifier else Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { onClose() } },
            contentAlignment = Alignment.BottomCenter,
        ) {
            Surface(
                shape = if (wide) RoundedCornerShape(20.dp) else RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
                color = MaterialTheme.colorScheme.surface,
                modifier = (if (wide) Modifier.widthIn(max = 520.dp) else Modifier.fillMaxWidth()).testTag("recipe-doc-step-sheet"),
            ) {
                Column(
                    Modifier.heightIn(max = if (wide) 640.dp else (screen.screenHeightDp * 0.85f).dp).verticalScroll(rememberScrollState()).padding(20.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    if (choosing && steam != null && !ro) {
                        val ui by vm.ui.collectAsStateWithLifecycle()
                        JugChooser(
                            step, steam.vesselId, ui.containers, ui.weightUnit,
                            onChoose = { field(StepField.VesselId(StepFieldVesselIdInner(it))); choosing = false },
                            onBack = { choosing = false }, onClose = onClose,
                        )
                        return@Column
                    }
                    Eyebrow("Step ${step.number}")
                    CoreTextField(
                        value = if (step.labelIsDefault) "" else step.label,
                        onValueChange = { edits.apply(RecipeEditOp.SetStepLabel(RecipeEditOpSetStepLabelInner(step.id, it.ifBlank { null }))) },
                        label = "Say",
                        placeholder = step.label,
                        modifier = Modifier.fillMaxWidth().testTag("recipe-doc-step-label"),
                    )
                    issuesOn(view, step.id).forEach { Note(it.text) }
                    when (val detail = step.detail) {
                        is StepDetail.Hand -> HandFields(detail, ro, ::field)
                        is StepDetail.Shot -> ShotFields(vm, detail, ro, ::field) { choosing = true }
                        is StepDetail.Water -> WaterFields(detail, ro, ::field)
                        is StepDetail.Steam -> {
                            val ui by vm.ui.collectAsStateWithLifecycle()
                            SteamStepRows(
                                detail.content, rememberSteamStepTimes(vm, ui)[step.id], ui, ro, ::field,
                                onChooseJug = { choosing = true }, onCalibrate = vm.steamMilk::openCalibration,
                            )
                        }
                        null -> Note("This step needs a newer Crema. It can be moved or removed, and is kept as it is.")
                    }
                    if (step.detail != null) {
                        CoreTextField(
                            value = step.prep.orEmpty(),
                            onValueChange = { field(StepField.Prep(StepFieldPrepInner(it.ifBlank { null }))) },
                            label = "Before it",
                            placeholder = "Small jug, 130 g milk",
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                        CremaButton(onClick = onClose, label = "Done", modifier = Modifier.testTag("recipe-doc-step-done"))
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HandFields(detail: StepDetail.Hand, ro: Boolean, field: (StepField) -> Unit) {
    val h = detail.content
    Text("Kind", style = MaterialTheme.typography.labelMedium)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        ManualKind.entries.forEach { k ->
            CremaButton(
                onClick = { field(StepField.HandKind(StepFieldHandKindInner(k))) },
                variant = if (k == h.kind) CremaButtonVariant.Filled else CremaButtonVariant.Outlined,
                label = k.string.replaceFirstChar { it.uppercase() },
                enabled = !ro,
                modifier = Modifier.testTag("recipe-doc-kind-${k.string}"),
            )
        }
    }
    // Target: Add or Total, grams; none for a step that weighs nothing.
    val target = h.target
    Text("Target", style = MaterialTheme.typography.labelMedium)
    CremaSegmentedButton(
        options = listOf(SegOption("none", "None"), SegOption("add", "Adds"), SegOption("total", "Total")),
        value = when (target?.mode) { null -> "none"; TargetMode.Add -> "add"; TargetMode.Total -> "total" },
        onChange = { m ->
            val t = when (m) {
                "add" -> Target(TargetMode.Add, target?.g ?: 50f, target?.on ?: DeviceRole.CupScale)
                "total" -> Target(TargetMode.Total, target?.g ?: 50f, target?.on ?: DeviceRole.CupScale)
                else -> null
            }
            field(StepField.Target(StepFieldTargetInner(t)))
        },
        compact = true,
        enabled = !ro,
    )
    if (target != null) {
        CremaStepper(
            label = if (target.mode == TargetMode.Total) "To" else "Add", value = target.g.toDouble(), unit = "g",
            step = CoreBounds.recipe.pourG.inc, min = CoreBounds.recipe.pourG.lo, max = CoreBounds.recipe.pourG.hi,
            fmt = { fmt("%.0f", it) },
            onChange = { field(StepField.Target(StepFieldTargetInner(target.copy(g = it.toFloat())))) },
            style = CremaStepperStyle.Boxed, enabled = !ro,
        )
    }
    // Time: none, or seconds.
    val time = h.durationS
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Time", style = MaterialTheme.typography.labelMedium, modifier = Modifier.weight(1f))
        CremaButton(
            onClick = { field(StepField.DurationS(StepFieldDurationSInner(if (time == null) 30u else null))) },
            variant = CremaButtonVariant.Text,
            label = if (time == null) "Add a time" else "No time",
            enabled = !ro,
        )
    }
    if (time != null) {
        CremaStepper(
            // "No time" is its own button, so the stepper starts at 1 s.
            label = "Seconds", value = time.toDouble(), unit = "s",
            step = CoreBounds.recipe.waitS.inc, min = maxOf(1.0, CoreBounds.recipe.waitS.lo), max = CoreBounds.recipe.waitS.hi,
            fmt = { fmt("%.0f", it) },
            onChange = { field(StepField.DurationS(StepFieldDurationSInner(it.toInt().coerceAtLeast(1).toUInt()))) },
            style = CremaStepperStyle.Boxed, enabled = !ro,
        )
    }
    Text("Ends", style = MaterialTheme.typography.labelMedium)
    CremaSegmentedButton(
        options = listOf(SegOption(StepAdvance.Auto.string, "Auto"), SegOption(StepAdvance.Manual.string, "On a tap")),
        value = h.advance.string,
        onChange = { a -> field(StepField.Advance(StepFieldAdvanceInner(StepAdvance.entries.first { it.string == a }))) },
        compact = true,
        enabled = !ro,
    )
}

@Composable
private fun ShotFields(vm: MainViewModel, detail: StepDetail.Shot, ro: Boolean, field: (StepField) -> Unit, onChooseProfile: () -> Unit) {
    val s = detail.content
    val ui by vm.ui.collectAsStateWithLifecycle()
    val current = ui.profiles.firstOrNull { it.id == s.profileId }
    Text("Profile", style = MaterialTheme.typography.labelMedium)
    // Opens the chooser; a read-only recipe's can't.
    Surface(
        onClick = onChooseProfile,
        enabled = !ro,
        shape = RoundedCornerShape(10.dp),
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f),
        modifier = Modifier.fillMaxWidth().testTag("recipe-doc-step-profile"),
    ) {
        Row(Modifier.padding(horizontal = 12.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(s.profileName, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    current?.subline ?: "Not in this library",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (!ro) PhIcon("caret-right", sizeDp = 18, contentDescription = null)
        }
    }
    val b = CoreBounds.recipe
    OptionalStepper("Dose", s.doseG, "g", b.shotDoseG.inc, b.shotDoseG.lo, b.shotDoseG.hi, 18f, ro) { field(StepField.ShotDoseG(StepFieldShotDoseGInner(it))) }
    // A dose saved above the range is kept; the brew clamps it (#1274).
    s.doseG?.takeIf { it > b.shotDoseG.hi }?.let { Note("Runs as ${fmt("%.0f", b.shotDoseG.hi)} g") }
    // A ratio yield (an imported 1:2 shot) is edited as a ratio, as on web; Set starts grams.
    when (val y = s.yieldTarget) {
        is YieldTarget.Ratio ->
            OptionalStepper("Yield", y.value, "× dose", b.shotYieldRatio.inc, b.shotYieldRatio.lo, b.shotYieldRatio.hi, 2f, ro) { r ->
                field(StepField.ShotYield(StepFieldShotYieldInner(r?.let { YieldTarget.Ratio(it) })))
            }
        else ->
            OptionalStepper("Yield", (y as? YieldTarget.Grams)?.value, "g", b.shotYieldG.inc, b.shotYieldG.lo, b.shotYieldG.hi, 36f, ro) { g ->
                field(StepField.ShotYield(StepFieldShotYieldInner(g?.let { YieldTarget.Grams(it) })))
            }
    }
    OptionalStepper("Temperature offset", s.tempOffsetC, "°C", b.shotTempOffsetC.inc, b.shotTempOffsetC.lo, b.shotTempOffsetC.hi, 0f, ro) { field(StepField.TempOffsetC(StepFieldTempOffsetCInner(it))) }
    OptionalStepper("Pre-infusion", s.preinfS, "s", b.shotPreinfS.inc, b.shotPreinfS.lo, b.shotPreinfS.hi, 8f, ro) { field(StepField.PreinfS(StepFieldPreinfSInner(it))) }
}

@Composable
private fun WaterFields(detail: StepDetail.Water, ro: Boolean, field: (StepField) -> Unit) {
    val w = detail.content
    val b = CoreBounds.recipe
    CremaSegmentedButton(
        options = listOf(SegOption(WaterMode.Grams.string, "Grams"), SegOption(WaterMode.TimesShot.string, "× shot")),
        value = w.mode.string,
        onChange = { m ->
            val mode = WaterMode.entries.first { it.string == m }
            field(StepField.WaterAmount(StepFieldWaterAmountInner(mode, if (mode == WaterMode.Grams) 100f else minOf(2f, w.timesShotMax ?: 2f))))
        },
        compact = true,
        enabled = !ro,
    )
    if (w.mode == WaterMode.Grams) {
        CremaStepper(
            label = "Water", value = w.value.toDouble(), unit = "g", step = b.waterG.inc, min = b.waterG.lo, max = b.waterG.hi,
            fmt = { fmt("%.0f", it) },
            onChange = { field(StepField.WaterAmount(StepFieldWaterAmountInner(WaterMode.Grams, it.toFloat()))) },
            style = CremaStepperStyle.Boxed, enabled = !ro,
        )
    } else {
        CremaStepper(
            label = "Water", value = w.value.toDouble(), unit = "× shot", step = b.waterTimesShot.inc, min = b.waterTimesShot.lo,
            // The most the shot before it takes, from the core (X68).
            max = w.timesShotMax?.toDouble() ?: b.waterTimesShot.hi,
            onChange = { field(StepField.WaterAmount(StepFieldWaterAmountInner(WaterMode.TimesShot, it.toFloat()))) },
            style = CremaStepperStyle.Boxed, enabled = !ro,
        )
    }
    // Past what the machine is sent; the step keeps its value (X68).
    w.runsAs?.let { Note(it) }
    OptionalStepper("Temperature", w.tempC, "°C", b.waterTempC.inc, b.waterTempC.lo, b.waterTempC.hi, 90f, ro) { field(StepField.WaterTempC(StepFieldWaterTempCInner(it))) }
}

/** A value the step may leave to the profile or the machine: "Use its own" or a stepper. */
@Composable
private fun OptionalStepper(
    label: String,
    value: Float?,
    unit: String,
    step: Double,
    min: Double,
    max: Double,
    seed: Float,
    ro: Boolean,
    onChange: (Float?) -> Unit,
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(label, style = MaterialTheme.typography.labelMedium, modifier = Modifier.weight(1f))
        CremaButton(
            onClick = { onChange(if (value == null) seed else null) },
            variant = CremaButtonVariant.Text,
            label = if (value == null) "Set" else "Follow the profile",
            enabled = !ro,
        )
    }
    if (value != null) {
        CremaStepper(
            value = value.toDouble(), unit = unit, step = step, min = min, max = max,
            onChange = { onChange(it.toFloat()) },
            style = CremaStepperStyle.Boxed, enabled = !ro,
        )
    }
}
