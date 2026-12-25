package coffee.crema.ui.screens

import coffee.crema.profiles.StepCap
import coffee.crema.ui.fmt
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.unit.sp
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.runtime.Composable
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.ui.draw.clip
import coffee.crema.core.Compare
import coffee.crema.core.ExitMetric
import coffee.crema.core.Pump
import coffee.crema.core.Transition
import coffee.crema.ui.CoreBounds
import coffee.crema.profiles.exitMetricFromWire
import coffee.crema.profiles.pumpFromWire
import coffee.crema.profiles.transitionFromWire
import coffee.crema.profiles.SegmentEdit
import coffee.crema.profiles.SegmentExit
import coffee.crema.profiles.limiterUnit
import coffee.crema.profiles.targetUnit
import coffee.crema.profiles.toEdit
import coffee.crema.profiles.unit
import coffee.crema.ui.formatRatio
import coffee.crema.profiles.SegmentLimiter
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.CremaIconButton
import coffee.crema.ui.components.CremaOptionalHeader
import coffee.crema.ui.components.CremaSplitLabel
import coffee.crema.ui.components.SplitOption
import coffee.crema.ui.components.fieldName
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import coffee.crema.ui.theme.JetBrainsMono
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.SegOption
import coffee.crema.ui.components.commitPendingTag
import coffee.crema.ui.components.rememberConfirmLeave
import coffee.crema.ui.components.rememberDirty
import kotlin.math.roundToInt

/*
 * Profile editor (the pushed `profile-edit` route) — M3, single full-width page.
 *
 * One vertical scroll of full-width numbered sections — 1 Details (name, notes,
 * pin), 2 Roast & tags, 3 Targets, 4 Limits (max volume / preinfuse steps / tank
 * temp), 5 Pressure profile (curve + segments). Save patches only these fields
 * into the profile's complete JSON (vm.saveProfile → patchCremaProfileJson) so
 * every wire-relevant field round-trips untouched to the DE1. Each segment is a
 * single horizontal row; the curve is a hand-rolled Canvas drag editor.
 */
private val TYPE_OPTIONS = listOf(SegOption("pressure", "Pressure"), SegOption("flow", "Flow"))
private val RAMP_OPTIONS = listOf(SegOption("smooth", "Smooth"), SegOption("fast", "Fast"))

@Composable
fun ProfileEditScreen(vm: MainViewModel, onBack: () -> Unit) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    // A new / duplicated profile lives in `draftProfile` (not yet in `profiles`);
    // an existing custom is found in the merged list. Both keyed by editingProfileId.
    val profile = ui.profiles.firstOrNull { it.id == ui.editingProfileId }
        ?: ui.draftProfile?.takeIf { it.id == ui.editingProfileId }

    // Any back-out discards an unsaved new / duplicated draft.
    val back: () -> Unit = { vm.cancelProfileEdit(); onBack() }

    if (profile == null) {
        BackHandler(onBack = back)
        Column(
            Modifier.fillMaxSize().padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            CremaIconButton(icon = "arrow-left", onClick = back)
            Text(
                "No profile selected.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        return
    }

    val isNew = ui.draftProfile?.id == profile.id

    // Field state seeded from the profile; re-seeds if the edited profile changes.
    var name by remember(profile.id) { mutableStateOf(profile.name) }
    var roast by remember(profile.id) { mutableStateOf(profile.roast) }
    val tags = remember(profile.id) {
        mutableStateListOf<String>().apply { addAll(profile.tags.filterNot { it.equals("Built-in", ignoreCase = true) }) }
    }
    val tagPending = remember(profile.id) { mutableStateOf("") }
    var pinned by remember(profile.id) { mutableStateOf(profile.pinned) }
    var notes by remember(profile.id) { mutableStateOf(profile.notes) }
    var author by remember(profile.id) { mutableStateOf(profile.author) }
    var beverage by remember(profile.id) { mutableStateOf(profile.beverageType) }
    var dose by remember(profile.id) { mutableStateOf(profile.dose.toDouble()) }
    var yieldG by remember(profile.id) { mutableStateOf(profile.yieldOut.toDouble()) }
    // g | 1:x (#662): the profile's own mode; null = grams.
    var targetRatio by remember(profile.id) { mutableStateOf(profile.ratioOrNull) }
    var maxVol by remember(profile.id) { mutableStateOf(profile.maxTotalVolumeMl.toDouble()) }
    var preinfuse by remember(profile.id) { mutableStateOf(profile.preinfuseStepCount.toDouble()) }
    var tankTemp by remember(profile.id) { mutableStateOf(profile.tankTemperatureC.toDouble()) }
    // Per-segment editable state (positional with the profile's segments).
    val segs = remember(profile.id) {
        mutableStateListOf<SegmentEdit>().apply {
            addAll(profile.segments.map { it.toEdit(profile.brewTemp) })
        }
    }
    // The profile's brew temperature is its first step's: it follows a direct
    // edit of segment 0's temperature live, and its own field shifts every step.
    val brewTemp = segs.firstOrNull()?.temp?.toDouble() ?: profile.brewTemp.toDouble()
    val draft = {
        ProfileEditDraft(
            name = name, roast = roast, tags = tags.toList(), pendingTag = tagPending.value.trim(),
            pinned = pinned, notes = notes, author = author, beverageType = beverage,
            dose = dose, yieldG = yieldG, maxTotalVolumeMl = maxVol, preinfuseStepCount = preinfuse,
            tankTemperatureC = tankTemp, brewTemp = brewTemp, segments = segs.toList(),
            targetRatio = targetRatio,
        )
    }
    // Back, the back arrow and "Discard changes" ask first when there are edits (#609).
    val dirty = rememberDirty(profile.id, draft())
    val confirmLeave = rememberConfirmLeave(dirty = dirty, onLeave = back)
    // Duplicate copies the profile as saved, as web's does from the list: with
    // edits it asks first, and Discard drops them before the copy opens (#684).
    val confirmDuplicate = rememberConfirmLeave(dirty = dirty, handleBack = false, guardsHost = false) {
        vm.duplicateInEditor(profile.id)
    }

    Column(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        Row(
            Modifier.fillMaxWidth().padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            CremaIconButton(icon = "arrow-left", onClick = confirmLeave)
            Eyebrow(
                if (isNew) "Profiles › New profile" else "Profiles › Edit profile",
                Modifier.weight(1f),
            )
            CremaButton(onClick = confirmLeave, variant = CremaButtonVariant.Text, label = "Discard changes")
            CremaButton(
                onClick = confirmDuplicate,
                variant = CremaButtonVariant.Tonal,
                icon = "copy",
                label = "Duplicate",
            )
            CremaButton(
                onClick = {
                    commitPendingTag(tags, tagPending)
                    draft().save(vm, profile.id)
                    onBack()
                },
                icon = "check",
                label = "Save profile",
            )
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)

        // One scroll of full-width numbered sections.
        Column(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(top = 16.dp, bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            // 1 — Details: the name (title), notes, and pin.
            Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.Top) {
                    Text("1", style = MaterialTheme.typography.bodyMedium.copy(fontFamily = JetBrainsMono), color = MaterialTheme.colorScheme.primary.copy(alpha = 0.7f), modifier = Modifier.padding(top = 8.dp))
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        // Title + favorite star (the pin toggle, copper when pinned).
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            BasicTextField(
                                value = name,
                                onValueChange = { name = it },
                                singleLine = true,
                                textStyle = MaterialTheme.typography.headlineMedium.copy(color = MaterialTheme.colorScheme.onSurface),
                                cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                                modifier = Modifier.weight(1f).fieldName("Profile name"),
                                decorationBox = { inner ->
                                    Box {
                                        if (name.isEmpty()) Text("Profile name", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                        inner()
                                    }
                                },
                            )
                            Box(
                                Modifier.size(40.dp).clip(CircleShape).clickable { pinned = !pinned },
                                contentAlignment = Alignment.Center,
                            ) {
                                PhIcon(if (pinned) "star-fill" else "star", sizeDp = 24, tint = if (pinned) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        // Notes — full width, compact height.
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Eyebrow("Notes")
                            OutlinedTextField(
                                value = notes,
                                onValueChange = { notes = it },
                                placeholder = { Text("Tasting notes, recipe intent…", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) },
                                textStyle = MaterialTheme.typography.bodyMedium,
                                modifier = Modifier.fillMaxWidth().fieldName("Notes"),
                                minLines = 2,
                                maxLines = 3,
                            )
                        }
                        // Author (web pe-author) shares a line with Tags.
                        Row(horizontalArrangement = Arrangement.spacedBy(24.dp), verticalAlignment = Alignment.Top) {
                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Eyebrow("Author")
                                OutlinedTextField(
                                    value = author,
                                    onValueChange = { author = it },
                                    placeholder = { Text("Who designed this profile?", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) },
                                    textStyle = MaterialTheme.typography.bodyMedium,
                                    singleLine = true,
                                    modifier = Modifier.width(320.dp).fieldName("Author"),
                                )
                            }
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Eyebrow("Tags")
                                TagChips(tags, tagPending)
                            }
                        }
                        // Roast + Beverage type share a full-width line.
                        Row(horizontalArrangement = Arrangement.spacedBy(24.dp), verticalAlignment = Alignment.Top) {
                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Eyebrow("Roast")
                                RoastChips(roast) { roast = it }
                            }
                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Eyebrow("Beverage type")
                                BeverageChips(beverage) { beverage = it }
                            }
                        }
                    }
                }
            }

            // 2 — Target + Limits: two grouped cards (Target | Limit), each a faint
            // copper frame with its own eyebrow.
            NumberedSection("2", "Target + Limits", "Recipe targets & optional caps") {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    GroupCard("Target", 4f) {
                        // The core's per-profile range (F6), like the Quick Controls dial.
                        val tempRange = vm.editorBrewTempRange(profile.id, segs.toList())
                            ?: (CoreBounds.qc.brewTempC.min.toDouble() to CoreBounds.qc.brewTempC.max.toDouble())
                        LabeledStepper("Brew temp", brewTemp, "°C", Modifier.weight(1f), 0.5, tempRange.first, tempRange.second, { target ->
                            // Every step moves with it, through the core; the field
                            // shows the first step's (clamped) temperature.
                            val shifted = vm.editorBrewTemp(profile.id, segs.toList(), target)
                            segs.clear(); segs.addAll(shifted)
                        })
                        LabeledStepper("Dose", dose, "g", Modifier.weight(1f), 0.1, CoreBounds.editor.doseG.min.toDouble(), CoreBounds.editor.doseG.max.toDouble(), { dose = it })
                        YieldModeStepper(targetRatio, yieldG, Modifier.weight(1f),
                            onRatio = { targetRatio = it },
                            onGrams = { yieldG = it },
                            onMode = { toRatio ->
                                if (toRatio != (targetRatio != null)) {
                                    val (r, g) = switchEditorYield(targetRatio, dose, yieldG)
                                    targetRatio = r; yieldG = g
                                }
                            },
                        )
                        LabeledRatio(dose, yieldG, Modifier.weight(1f), targetRatio)
                    }
                    GroupCard("Limit", 3f) {
                        LimitTile("Max volume", maxVol, "ml", Modifier.weight(1f), maxVol > 0.0, { maxVol = if (maxVol > 0.0) 0.0 else 50.0 }, 10.0, CoreBounds.editor.maxTotalVolumeMl.min.toDouble(), CoreBounds.editor.maxTotalVolumeMl.max.toDouble(), { maxVol = it })
                        LimitTile("Preinfuse steps", preinfuse, null, Modifier.weight(1f), preinfuse > 0.0, { preinfuse = if (preinfuse > 0.0) 0.0 else 1.0 }, 1.0, 0.0, 10.0, { preinfuse = it })
                        LimitTile("Tank temp", tankTemp, "°C", Modifier.weight(1f), tankTemp > 0.0, { tankTemp = if (tankTemp > 0.0) 0.0 else 92.0 }, 1.0, CoreBounds.editor.tankTempC.min.toDouble(), CoreBounds.editor.tankTempC.max.toDouble(), { tankTemp = it })
                    }
                }
            }

            // 3 — Pressure profile: the curve, then the segments. Reset rides the
            // title line; the total time sits in the graph's bottom-right (copper).
            val totalS = segs.sumOf { it.time.toDouble() }
            NumberedSection(
                "3", "Pressure profile",
                // Web pe-chart sub: "N segments · Xs total · drag the dots or edit the rows below".
                "${segs.size} segments · ${fmt("%.0f", totalS)}s total · drag the dots or edit the segments below",
                trailing = {
                    CremaButton(
                        onClick = {
                            segs.clear()
                            segs.addAll(profile.segments.map { it.toEdit(profile.brewTemp) })
                        },
                        variant = CremaButtonVariant.Text,
                        icon = "arrow-counter-clockwise",
                        label = "Reset",
                    )
                },
            ) {
                Box(
                    Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainerLowest).padding(12.dp),
                ) {
                    ProfileCurveChart(
                        targets = segs.map { it.target },
                        times = segs.map { it.time },
                        modes = segs.map { it.mode },
                        ramps = segs.map { it.ramp },
                        temps = segs.map { it.temp },
                        modifier = Modifier.fillMaxWidth().height(300.dp),
                        onSegmentEdit = { i, target, time ->
                            if (i in segs.indices) segs[i] = segs[i].copy(target = target, time = time)
                        },
                    )
                    Text(
                        "${segs.sumOf { it.time.toDouble() }.toInt()} s",
                        modifier = Modifier.align(Alignment.BottomEnd).padding(end = 8.dp, bottom = 6.dp),
                        style = TextStyle(fontFamily = JetBrainsMono, fontSize = 15.sp, fontFeatureSettings = "tnum"),
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
                // A profile saved before the 20-step limit: say what to change (#6 #6).
                StepCap.note(segs.size)?.let { note ->
                    Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Eyebrow("Segments", Modifier.weight(1f))
                    CremaButton(
                        // The DE1 runs at most MAX_PROFILE_STEPS (20) frames.
                        enabled = StepCap.canAdd(segs.size),
                        onClick = {
                            val last = segs.lastOrNull()
                            segs.add(
                                SegmentEdit(
                                    name = "New segment",
                                    mode = last?.mode ?: Pump.Pressure,
                                    ramp = last?.ramp ?: Transition.Smooth,
                                    target = last?.target ?: 6f,
                                    time = 6f,
                                    temp = last?.temp ?: brewTemp.toFloat(),
                                    tempSensor = last?.tempSensor ?: "coffee",
                                    volume = last?.volume,
                                ),
                            )
                        },
                        icon = "plus",
                        label = "Add",
                    )
                }
                if (segs.isEmpty()) {
                    Text("This profile has no segments.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                segs.forEachIndexed { i, seg ->
                    SegmentRowFull(
                        index = i,
                        seg = seg,
                        deletable = segs.size > 1,
                        onEdit = { if (i in segs.indices) segs[i] = it },
                        onDelete = { if (i in segs.indices) segs.removeAt(i) },
                    )
                }
            }
        }
    }
}

// ── A full segment as ONE horizontal row (web .pe-seg). The name column carries
// the number (top-left), name, and labelled Type / Ramp pills; the field cells
// bottom-pad 6dp so every stepper bottom-aligns with the Max+Tolerance card. ───
@Composable
private fun SegmentRowFull(
    index: Int,
    seg: SegmentEdit,
    deletable: Boolean,
    onEdit: (SegmentEdit) -> Unit,
    onDelete: () -> Unit,
) {
    val isFlow = seg.mode == Pump.Flow
    val exitOn = seg.exit != null
    val exView = seg.exit ?: SegmentExit(ExitMetric.Flow, Compare.Over, 4f)
    val limOn = seg.limiter != null
    val lmView = seg.limiter ?: SegmentLimiter(6f, 0.6f)
    val segVolOn = (seg.volume ?: 0) > 0
    // The editor's ranges, from the core's table (F8): they apply when a
    // field is edited; a stored value outside them shows as it is.
    val eb = CoreBounds.editor
    CremaCard(Modifier.fillMaxWidth(), container = MaterialTheme.colorScheme.surfaceContainerHigh) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 12.dp),
            verticalAlignment = Alignment.Bottom,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // Name column: number + name (top), then labelled Type / Ramp pills.
            // 156dp (was 178) so the 7" tablet leaves the dense value cells enough
            // width — Type/Ramp are 2-option pills that fit comfortably here.
            Column(Modifier.width(156.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Box(
                        Modifier.size(20.dp).clip(CircleShape).background(MaterialTheme.colorScheme.secondaryContainer),
                        contentAlignment = Alignment.Center,
                    ) { Text("${index + 1}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSecondaryContainer) }
                    BasicTextField(
                        value = seg.name,
                        onValueChange = { onEdit(seg.copy(name = it)) },
                        singleLine = true,
                        textStyle = MaterialTheme.typography.bodyMedium.copy(color = MaterialTheme.colorScheme.onSurface),
                        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                        modifier = Modifier.weight(1f).fieldName("Segment ${index + 1} name"),
                        decorationBox = { inner ->
                            Box {
                                if (seg.name.isEmpty()) Text("Segment ${index + 1}", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                                inner()
                            }
                        },
                    )
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Eyebrow("Type", Modifier.width(34.dp))
                    Box(Modifier.weight(1f)) { MiniSegmented(TYPE_OPTIONS, (seg.mode ?: Pump.Pressure).string) { onEdit(seg.copy(mode = pumpFromWire(it))) } }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Eyebrow("Ramp", Modifier.width(34.dp))
                    Box(Modifier.weight(1f)) { MiniSegmented(RAMP_OPTIONS, (seg.ramp ?: Transition.Smooth).string) { onEdit(seg.copy(ramp = transitionFromWire(it))) } }
                }
            }

            SegCell(1f) {
                Eyebrow("Target")
                CremaStepper(value = seg.target.toDouble(), unit = seg.targetUnit(), step = 0.1, min = 0.0, max = if (isFlow) eb.flowMlS.max.toDouble() else eb.pressureBar.max.toDouble(), onChange = { onEdit(seg.copy(target = it.toFloat())) }, style = CremaStepperStyle.BoxedDense)
            }
            SegCell(1f) {
                Eyebrow("Time")
                CremaStepper(value = seg.time.toDouble(), unit = "s", step = 0.5, min = eb.segmentTimeS.min.toDouble(), max = eb.segmentTimeS.max.toDouble(), onChange = { onEdit(seg.copy(time = it.toFloat())) }, style = CremaStepperStyle.BoxedDense)
            }
            SegCell(1.15f) {
                CremaSplitLabel(prefix = "Temp", icon = "thermometer", options = listOf(SplitOption("coffee", "Coffee", icon = "coffee"), SplitOption("water", "Water", icon = "drop")), value = seg.tempSensor ?: "coffee", onChange = { onEdit(seg.copy(tempSensor = it)) })
                CremaStepper(value = (seg.temp ?: 93f).toDouble(), unit = "°C", step = 0.5, min = eb.segmentTempC.min.toDouble(), max = eb.segmentTempC.max.toDouble(), onChange = { onEdit(seg.copy(temp = it.toFloat())) }, style = CremaStepperStyle.BoxedDense)
            }
            SegCell(1f) {
                CremaOptionalHeader("Volume", segVolOn, { onEdit(seg.copy(volume = if (segVolOn) null else 50)) })
                CremaStepper(value = (seg.volume ?: 0).toDouble(), unit = "ml", step = 5.0, min = eb.segmentVolumeMl.min.toDouble(), max = eb.segmentVolumeMl.max.toDouble(), onChange = { onEdit(seg.copy(volume = it.roundToInt().takeIf { v -> v > 0 })) }, fmt = { fmt("%.0f", it) }, style = CremaStepperStyle.BoxedDense, enabled = segVolOn)
            }
            SegCell(1.5f) {
                CremaSplitLabel(
                    prefix = "Exit",
                    icon = "sign-out",
                    dot = true,
                    dotOn = exitOn,
                    onDot = { onEdit(seg.copy(exit = if (exitOn) null else SegmentExit(ExitMetric.Flow, Compare.Over, 4f))) },
                    options = listOf(SplitOption("pressure", "Pressure", icon = "gauge"), SplitOption("flow", "Flow", icon = "drop")),
                    value = (exView.metric ?: ExitMetric.Flow).string,
                    onChange = { m -> if (exitOn) onEdit(seg.copy(exit = seg.exit?.copy(metric = exitMetricFromWire(m)))) },
                )
                CremaStepper(
                    value = (exView.threshold ?: 4f).toDouble(),
                    unit = exView.unit(),
                    step = 0.1, min = 0.0, max = if (exView.metric == ExitMetric.Pressure) eb.pressureBar.max.toDouble() else eb.flowMlS.max.toDouble(),
                    onChange = { v -> if (exitOn) onEdit(seg.copy(exit = seg.exit?.copy(threshold = v.toFloat()))) },
                    style = CremaStepperStyle.BoxedDense,
                    enabled = exitOn,
                    compareSymbol = if ((exView.compare ?: Compare.Over) == Compare.Over) ">" else "<",
                    onCompare = { if (exitOn) onEdit(seg.copy(exit = seg.exit?.copy(compare = if ((exView.compare ?: Compare.Over) == Compare.Over) Compare.Under else Compare.Over))) },
                )
            }
            // Max + Tolerance — a paired, gated group in a faint copper card.
            SegCellGroup(2f) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    CremaOptionalHeader("Max", limOn, { onEdit(seg.copy(limiter = if (limOn) null else SegmentLimiter(6f, 0.6f))) })
                    CremaStepper(value = lmView.value.toDouble(), unit = seg.limiterUnit(), step = 0.1, min = 0.0, max = if (seg.mode == Pump.Flow) eb.pressureBar.max.toDouble() else eb.flowMlS.max.toDouble(), onChange = { v -> if (limOn) onEdit(seg.copy(limiter = seg.limiter?.copy(value = v.toFloat()))) }, style = CremaStepperStyle.BoxedDense, enabled = limOn)
                }
                // Tolerance is gated by the Max dot — fade the whole cell (eyebrow
                // included) when Max is off.
                Column(Modifier.weight(1f).alpha(if (limOn) 1f else 0.4f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Eyebrow("Tolerance")
                    CremaStepper(value = lmView.range.toDouble(), unit = null, step = 0.1, min = eb.limiterRange.min.toDouble(), max = eb.limiterRange.max.toDouble(), onChange = { v -> if (limOn) onEdit(seg.copy(limiter = seg.limiter?.copy(range = v.toFloat()))) }, style = CremaStepperStyle.BoxedDense)
                }
            }

            // Delete — subtle, faded (PWA .pe-seg-del).
            if (deletable) {
                Box(
                    Modifier.align(Alignment.CenterVertically).size(26.dp).clip(CircleShape).clickable(onClick = onDelete),
                    contentAlignment = Alignment.Center,
                ) { PhIcon("trash", sizeDp = 13, tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.4f)) }
            }
        }
    }
}

// A plain field cell: header + stepper, bottom-aligned within the row (6dp bottom
// pad matches the grouped frame's inset so all steppers sit on one line).
@Composable
private fun RowScope.SegCell(weight: Float, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.weight(weight).padding(bottom = 6.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
        content = content,
    )
}

// A paired group of cells in a faint copper-tinted card (PWA .pe-seg-cell.is-grouped).
@Composable
private fun RowScope.SegCellGroup(weight: Float, content: @Composable RowScope.() -> Unit) {
    Row(
        Modifier.weight(weight)
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.05f))
            .border(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.25f), RoundedCornerShape(8.dp))
            .padding(6.dp),
        verticalAlignment = Alignment.Bottom,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        content = content,
    )
}

/** Map a stored ProfileSegment to the editor's SegmentEdit (fills sensible defaults). */
// (ProfileSegment.toEdit moved to coffee.crema.profiles.SegmentEditExt — shared with phone.)

// ── A numbered settings section: hairline rule, mono number + serif title + sub,
// then body (matches the bean-creation BeBlock). ──────────────────────────────
@Composable
private fun NumberedSection(n: String, title: String, sub: String, trailing: (@Composable () -> Unit)? = null, content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        // Number · title · sub on one baseline (sub to the RIGHT of the title); an
        // optional trailing action (e.g. Reset) right-justifies on the same line.
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(n, style = MaterialTheme.typography.bodyMedium.copy(fontFamily = JetBrainsMono), color = MaterialTheme.colorScheme.primary.copy(alpha = 0.7f), modifier = Modifier.alignByBaseline())
                Text(title, style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.onSurface, modifier = Modifier.alignByBaseline())
                Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.alignByBaseline())
            }
            if (trailing != null) trailing()
        }
        content()
    }
}

// ── A labelled group card (Target / Limit) — a faint copper frame with an
// eyebrow header over a row of tiles (the PWA .pe-seg-cell.is-grouped look). ───
@Composable
private fun RowScope.GroupCard(label: String, weight: Float, content: @Composable RowScope.() -> Unit) {
    Column(
        Modifier.weight(weight)
            .clip(RoundedCornerShape(10.dp))
            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.05f))
            .border(1.dp, MaterialTheme.colorScheme.primary.copy(alpha = 0.22f), RoundedCornerShape(10.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Eyebrow(label)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), content = content)
    }
}

// ── Targets/Limits tiles — the eyebrow (or dot header) sits ABOVE a compact
// stepper box. ────────────────────────────────────────────────────────────────
@Composable
private fun LabeledStepper(label: String, value: Double, unit: String?, modifier: Modifier, step: Double, min: Double, max: Double, onChange: (Double) -> Unit, fmt: (Double) -> String = { fmt("%.1f",  it) }) {
    CremaStepper(label = label, value = value, unit = unit, onChange = onChange, step = step, min = min, max = max, fmt = fmt, modifier = modifier, style = CremaStepperStyle.Boxed)
}

@Composable
private fun LimitTile(label: String, value: Double, unit: String?, modifier: Modifier, on: Boolean, onToggle: () -> Unit, step: Double, min: Double, max: Double, onChange: (Double) -> Unit) {
    CremaStepper(
        value = value, unit = unit, onChange = onChange, step = step, min = min, max = max,
        fmt = { fmt("%.0f",  it) }, modifier = modifier, style = CremaStepperStyle.Boxed,
        enabled = on, header = { CremaOptionalHeader(label, on, onToggle) },
    )
}

/** The Yield field with its `g | 1:x` toggle (#662): grams, or the ratio. */
@Composable
private fun YieldModeStepper(
    ratio: Double?,
    yieldG: Double,
    modifier: Modifier,
    onRatio: (Double) -> Unit,
    onGrams: (Double) -> Unit,
    onMode: (toRatio: Boolean) -> Unit,
) {
    CremaStepper(
        value = ratio ?: yieldG,
        unit = if (ratio != null) null else "g",
        onChange = { if (ratio != null) onRatio(it) else onGrams(it) },
        step = if (ratio != null) 0.1 else 0.5,
        min = if (ratio != null) CoreBounds.editor.ratio.min.toDouble() else CoreBounds.editor.yieldG.min.toDouble(),
        max = if (ratio != null) CoreBounds.editor.ratio.max.toDouble() else CoreBounds.editor.yieldG.max.toDouble(),
        fmt = { if (ratio != null) "1:" + fmt("%.1f", it) else fmt("%.1f", it) },
        modifier = modifier,
        style = CremaStepperStyle.Boxed,
        header = {
            coffee.crema.ui.components.CremaSplitLabel(
                prefix = "Yield",
                options = listOf(coffee.crema.ui.components.SplitOption("grams", "g"), coffee.crema.ui.components.SplitOption("ratio", "1:x")),
                value = if (ratio != null) "ratio" else "grams",
                onChange = { onMode(it == "ratio") },
            )
        },
    )
}

@Composable
private fun LabeledRatio(dose: Double, yieldG: Double, modifier: Modifier, ratio: Double? = null) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.Bottom) {
            Eyebrow(if (ratio != null) "Yield" else "Ratio", Modifier.weight(1f), color = MaterialTheme.colorScheme.primary)
            Text("Computed", style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp, letterSpacing = 0.4.sp), color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.4f))
        }
        Box(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(MaterialTheme.colorScheme.primary.copy(alpha = 0.12f)).padding(horizontal = 12.dp, vertical = 9.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            Text(
                if (ratio != null) "= " + fmt("%.1f", editorYieldG(ratio, dose, yieldG)) + " g" else formatRatio(dose, yieldG),
                style = CremaTheme.readout.readoutSm.copy(fontSize = 18.sp), color = MaterialTheme.colorScheme.primary, maxLines = 1,
            )
        }
    }
}

// ── Deselectable roast chips — Light / Medium / Dark; tapping the active one
// clears to null (no explicit "None"). ───────────────────────────────────────
@Composable
private fun RoastChips(value: String?, onChange: (String?) -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        listOf("light" to "Light", "medium" to "Medium", "dark" to "Dark").forEach { (id, label) ->
            val active = value == id
            Box(
                Modifier
                    .width(84.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHigh)
                    .clickable { onChange(if (active) null else id) }
                    .padding(vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(label, style = MaterialTheme.typography.labelLarge, color = if (active) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

// Beverage-type chips (web beverageTypeOptions); lowercase wire values match
// the web/core `beverageType` strings. NOT deselectable: the Rust
// CremaProfile.beverage_type is a non-optional enum (no "none" on the wire),
// so a cleared chip would silently revert to the stored value on save.
@Composable
private fun BeverageChips(value: String?, onChange: (String?) -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        listOf(
            "espresso" to "Espresso",
            "pourover" to "Pourover",
            "manual" to "Manual",
            "cleaning" to "Cleaning",
            "calibrate" to "Calibrate",
        ).forEach { (id, label) ->
            val active = value == id
            Box(
                Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHigh)
                    .clickable { onChange(id) }
                    .padding(horizontal = 14.dp, vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(label, style = MaterialTheme.typography.labelLarge, color = if (active) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

// ── Small segmented pill (Type / Ramp), for the segment row's name column. ────
@Composable
private fun MiniSegmented(options: List<SegOption>, value: String, onChange: (String) -> Unit) {
    Row(
        Modifier.clip(RoundedCornerShape(7.dp)).background(MaterialTheme.colorScheme.surfaceContainerHighest).padding(2.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        options.forEach { opt ->
            val active = value == opt.id
            Box(
                Modifier
                    .weight(1f)
                    .clip(RoundedCornerShape(5.dp))
                    .background(if (active) MaterialTheme.colorScheme.primary else Color.Transparent)
                    .clickable { onChange(opt.id) }
                    .padding(vertical = 4.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(opt.label, style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, fontWeight = FontWeight.SemiBold), color = if (active) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
            }
        }
    }
}

/**
 * The tag editor (PWA TagInput) — copper tag chips each with an ✕ to remove, then
 * a dashed faint "+ Add tag" chip that swaps to a copper-bordered inline input on
 * tap (autofocus, "New tag…"); Enter or blur commits and the chip returns.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TagChips(tags: SnapshotStateList<String>, pending: MutableState<String>) {
    var adding by remember { mutableStateOf(false) }
    var draft by pending
    var wasFocused by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val copper = MaterialTheme.colorScheme.primary
    val tint = MaterialTheme.colorScheme.onSurface

    // Draft lives in [pending] so the editor's Save can commit an
    // uncommitted tag too (geota/crema#73).
    fun commit() {
        commitPendingTag(tags, pending)
        adding = false
        wasFocused = false
    }

    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        tags.toList().forEach { tag ->
            Row(
                Modifier.clip(RoundedCornerShape(999.dp)).background(copper.copy(alpha = 0.10f)).border(1.dp, copper.copy(alpha = 0.35f), RoundedCornerShape(999.dp)).padding(start = 12.dp, end = 6.dp, top = 8.dp, bottom = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Text(tag, style = MaterialTheme.typography.labelLarge, color = copper)
                Box(
                    Modifier.size(18.dp).clip(CircleShape).clickable { tags.remove(tag) },
                    contentAlignment = Alignment.Center,
                ) { PhIcon("x", sizeDp = 11, tint = copper.copy(alpha = 0.7f)) }
            }
        }
        if (adding) {
            BasicTextField(
                value = draft,
                onValueChange = { draft = it },
                singleLine = true,
                textStyle = MaterialTheme.typography.labelLarge.copy(color = tint),
                cursorBrush = SolidColor(copper),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { commit() }),
                modifier = Modifier
                    .fieldName("New tag")
                    .width(132.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(tint.copy(alpha = 0.05f))
                    .border(1.dp, copper, RoundedCornerShape(999.dp))
                    .padding(horizontal = 12.dp, vertical = 8.dp)
                    .focusRequester(focus)
                    .onFocusChanged { fs ->
                        if (fs.isFocused) wasFocused = true
                        else if (wasFocused) commit()
                    },
                decorationBox = { inner ->
                    Box(contentAlignment = Alignment.CenterStart) {
                        if (draft.isEmpty()) Text("New tag…", style = MaterialTheme.typography.labelLarge, color = tint.copy(alpha = 0.4f))
                        inner()
                    }
                },
            )
            LaunchedEffect(Unit) { focus.requestFocus() }
        } else {
            Row(
                Modifier.dashedBorder(tint.copy(alpha = 0.35f)).clip(RoundedCornerShape(999.dp)).clickable { adding = true }.padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                PhIcon("plus", sizeDp = 13, tint = tint.copy(alpha = 0.55f))
                Text("Add tag", style = MaterialTheme.typography.labelLarge, color = tint.copy(alpha = 0.55f))
            }
        }
    }
}

/** A dashed rounded-square outline (PWA .pe-tag-add, squared to match Roast chips). */
private fun Modifier.dashedBorder(color: Color) = this.drawBehind {
    val sw = 1.dp.toPx()
    val r = size.height / 2f // pill — follows the chip's rounded shape
    drawRoundRect(
        color = color,
        topLeft = Offset(sw / 2f, sw / 2f),
        size = Size(size.width - sw, size.height - sw),
        cornerRadius = CornerRadius(r, r),
        style = Stroke(width = sw, pathEffect = PathEffect.dashPathEffect(floatArrayOf(7f, 5f), 0f)),
    )
}

// (EditStepper / StepperBox / EditStepBtn removed — routed through CremaStepper.)
