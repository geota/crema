package coffee.crema.ui.recipes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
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
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.brew.brewMethodPickerPresets
import coffee.crema.brew.methodLabel
import coffee.crema.core.BrewChange
import coffee.crema.core.BrewChangeDoseGInner
import coffee.crema.core.BrewChangeMethodInner
import coffee.crema.core.BrewChangeTempCInner
import coffee.crema.core.BrewChangeWaterInner
import coffee.crema.core.BrewChangeWaterModeInner
import coffee.crema.core.DeviceRole
import coffee.crema.core.IssueTier
import coffee.crema.core.RecipeEditOp
import coffee.crema.core.RecipeEditOpAddStepInner
import coffee.crema.core.RecipeEditOpMoveStepInner
import coffee.crema.core.RecipeEditOpRemoveStepInner
import coffee.crema.core.RecipeEditOpSetBrewInner
import coffee.crema.core.RecipeEditOpSetDetailsInner
import coffee.crema.core.RecipeEditOpSetIconInner
import coffee.crema.core.RecipeEditOpSetNameInner
import coffee.crema.core.RecipeEditOpSetPinnedInner
import coffee.crema.core.RecipeEditOpSetWeighOnInner
import coffee.crema.core.RecipeEditorView
import coffee.crema.core.RecipeIssue
import coffee.crema.core.ShotProfile
import coffee.crema.core.StepDetail
import coffee.crema.core.StepKindInfo
import coffee.crema.core.StepKindName
import coffee.crema.core.StepView
import coffee.crema.core.SteamStepTime
import coffee.crema.core.SuggestedName
import coffee.crema.core.YieldMode
import coffee.crema.core.YieldTarget
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.stepEditLine
import coffee.crema.ui.activeProfile
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaFilterDropdown
import coffee.crema.ui.components.CremaOverflowMenu
import coffee.crema.ui.components.CremaSegmentedButton
import coffee.crema.ui.components.CremaStepper
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.CremaSwitch
import coffee.crema.ui.components.CremaTextField
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.OverflowItem
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.components.SegOption
import coffee.crema.ui.components.SortKey
import coffee.crema.ui.components.rememberConfirmLeave
import coffee.crema.ui.fmt
import coffee.crema.ui.phone.components.CremaPhoneBackBar
import coffee.crema.ui.CoreBounds
import coffee.crema.ui.hi
import coffee.crema.ui.inc
import coffee.crema.ui.lo

/*
 * The recipe editor (recipes-unified §6.2, R11): one column of rows drawn
 * from the core's `RecipeEditorView`, every change a `recipe_edit` op
 * ([RecipeDocEdits]). Groups: the name and chain, Hand brew (only with one),
 * Steps (tap a step for its sheet; ⋯ Move up, Move down, Remove with Undo),
 * Add a step (The machine, By hand), Details. Issues sit on their rows; Save
 * is off while one blocks it. A built-in is read-only (Duplicate to edit).
 */

private val EDITOR_SHEET_WIDTH = 560.dp
private val EDITOR_MAX_WIDTH = 640.dp

/** The name the editor shows grey when the recipe has none. */
internal fun suggestedNameText(s: SuggestedName): String = when (s) {
    is SuggestedName.Text -> s.content.name
    is SuggestedName.Method -> methodLabel(s.content.method)
}

/** The issues on [stepId] (null = the recipe's own). */
internal fun issuesOn(view: RecipeEditorView, stepId: String?): List<RecipeIssue> = view.issues.filter { it.stepId == stepId }

@Composable
fun RecipeDocEditorBody(vm: MainViewModel, d: RecipeDocDraft, modifier: Modifier = Modifier) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val edits = vm.recipeDocEdits
    val view = d.view
    val ro = view.readOnly
    Column(modifier, verticalArrangement = Arrangement.spacedBy(14.dp)) {
        if (ro) {
            Note("A built-in recipe. Duplicate it to make it yours.")
        }
        // ── The recipe's own issues, and whether it can run.
        // The group below says itself that a grinder isn't in Devices; the note
        // stays for a model it doesn't show.
        val shownGrinders = if (ro) emptyList() else view.grinders
        val allGrindersShown = d.grinderModels().all { m -> shownGrinders.any { it.model == m } }
        issuesOn(view, null)
            .filterNot { allGrindersShown && it.code == coffee.crema.core.IssueCode.GrinderSettingsOtherModel }
            .forEach { IssueLine(it) }
        if (view.blocksRun > 0u) {
            Note(if (view.blocksRun == 1u) "1 thing to fix before it can run" else "${view.blocksRun} things to fix before it can run")
        }
        // ── Name and chain.
        var pickingIcon by rememberSaveable(d.id) { mutableStateOf(false) }
        val method = view.brew?.method
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Box(
                Modifier.clip(RoundedCornerShape(16.dp))
                    .clickable(enabled = !ro, onClickLabel = "Change the icon", role = Role.Button) { pickingIcon = true }
                    .testTag("recipe-doc-icon-edit"),
            ) {
                RecipeIcon(view.icon, method, 56, Modifier.padding(4.dp))
                if (!ro) {
                    Box(
                        Modifier.align(Alignment.BottomEnd).size(22.dp).background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) { PhIcon("pencil-simple", sizeDp = 12, tint = MaterialTheme.colorScheme.onSurface) }
                }
            }
            CoreTextField(
                value = view.name,
                onValueChange = { edits.apply(RecipeEditOp.SetName(RecipeEditOpSetNameInner(it))) },
                label = "Name",
                placeholder = suggestedNameText(view.suggestedName),
                modifier = Modifier.weight(1f).testTag("recipe-doc-name"),
            )
        }
        if (pickingIcon && !ro) {
            RecipeIconSheet(
                name = view.name.ifBlank { suggestedNameText(view.suggestedName) },
                picked = view.icon,
                method = method,
                wide = LocalConfiguration.current.screenWidthDp >= 840,
                onPick = { edits.apply(RecipeEditOp.SetIcon(RecipeEditOpSetIconInner(it))) },
                onClose = { pickingIcon = false },
            )
        }
        if (view.chain.isNotEmpty()) {
            Note(view.chain.joinToString(" → ") { it.text ?: it.glyph })
        }
        // ── Hand brew.
        view.brew?.let { brew ->
            Eyebrow("Hand brew")
            // The core's recipe editor table (#1240), as web's.
            val rb = CoreBounds.recipe
            val methods = brewMethodPickerPresets()
            CremaFilterDropdown(
                icon = "coffee",
                // A method the presets don't name (an import's "v60") stays selectable as itself.
                keys = methods.map { SortKey(it.id, it.label) }.let { keys ->
                    if (keys.any { it.id == brew.method }) keys else listOf(SortKey(brew.method, methodLabel(brew.method))) + keys
                },
                selectedKey = brew.method,
                onKeyChange = { edits.apply(setBrew(BrewChange.Method(BrewChangeMethodInner(it)))) },
            )
            CremaStepper(
                label = "Coffee", value = brew.doseG.toDouble(), unit = "g", step = rb.brewDoseG.inc, min = rb.brewDoseG.lo, max = rb.brewDoseG.hi,
                onChange = { edits.apply(setBrew(BrewChange.DoseG(BrewChangeDoseGInner(it.toFloat())))) },
                style = CremaStepperStyle.Boxed, enabled = !ro,
            )
            val ratio = brew.water is YieldTarget.Ratio
            CremaSegmentedButton(
                options = listOf(SegOption("g", "g"), SegOption("ratio", "1:x")),
                value = if (ratio) "ratio" else "g",
                onChange = { m -> edits.apply(setBrew(BrewChange.WaterMode(BrewChangeWaterModeInner(if (m == "ratio") YieldMode.Ratio else YieldMode.Grams)))) },
                compact = true,
                enabled = !ro,
            )
            when (val w = brew.water) {
                is YieldTarget.Ratio -> CremaStepper(
                    label = "Water", value = w.value.toDouble(), unit = "1:x", step = rb.brewRatio.inc, min = rb.brewRatio.lo, max = rb.brewRatio.hi,
                    onChange = { edits.apply(setBrew(BrewChange.Water(BrewChangeWaterInner(YieldTarget.Ratio(it.toFloat()))))) },
                    style = CremaStepperStyle.Boxed, enabled = !ro,
                )
                is YieldTarget.Grams -> CremaStepper(
                    label = "Water", value = w.value.toDouble(), unit = "g", step = rb.brewWaterG.inc, min = rb.brewWaterG.lo, max = rb.brewWaterG.hi,
                    fmt = { fmt("%.0f", it) },
                    onChange = { edits.apply(setBrew(BrewChange.Water(BrewChangeWaterInner(YieldTarget.Grams(it.toFloat()))))) },
                    style = CremaStepperStyle.Boxed, enabled = !ro,
                )
            }
            CremaStepper(
                label = "Temperature", value = (brew.tempC ?: 93f).toDouble(), unit = "°C", step = rb.brewTempC.inc, min = rb.brewTempC.lo, max = rb.brewTempC.hi,
                fmt = { fmt("%.0f", it) },
                onChange = { edits.apply(setBrew(BrewChange.TempC(BrewChangeTempCInner(it.toFloat())))) },
                style = CremaStepperStyle.Boxed, enabled = !ro,
            )
        }
        // ── Steps.
        Eyebrow("Steps")
        // For every weight below, so it comes first (#877). The core offers it
        // only with no step that needs the machine.
        view.weighOn?.let { on ->
            if (on == DeviceRole.DoseScale || ui.doseScale.setUp) {
                WeighOnRow(on, enabled = !ro) { edits.apply(RecipeEditOp.SetWeighOn(RecipeEditOpSetWeighOnInner(it))) }
            }
        }
        if (view.steps.isEmpty()) Note("No steps yet. Add the first one below.")
        val times = rememberSteamStepTimes(vm, ui)
        view.steps.forEachIndexed { i, s ->
            StepRow(
                s = s,
                // The core leaves a Steam step's milk, jug and time to the shell's words.
                second = (s.detail as? StepDetail.Steam)?.content?.let { steam ->
                    stepEditLine(steam, times[s.id], ui.containers.firstOrNull { it.id == steam.vesselId }?.name, ui.tempUnit)
                } ?: s.secondary,
                issues = issuesOn(view, s.id),
                readOnly = ro,
                first = i == 0,
                last = i == view.steps.lastIndex,
                onOpen = { edits.openSheet(s.id) },
                onMove = { to -> edits.apply(RecipeEditOp.MoveStep(RecipeEditOpMoveStepInner(s.id, to.toUInt()))) },
                onRemove = { edits.apply(RecipeEditOp.RemoveStep(RecipeEditOpRemoveStepInner(s.id))) },
                index = i,
            )
        }
        if (d.undo != null) {
            Row(
                Modifier.fillMaxWidth().testTag("recipe-doc-undo"),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Step removed", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                CremaButton(onClick = { edits.undo() }, variant = CremaButtonVariant.Text, label = "Undo")
            }
        }
        // ── Add a step.
        if (!ro) {
            AddStepGroups(
                view = view,
                onAdd = { kind ->
                    val before = view.steps.map { it.id }.toSet()
                    val profile = vm.ui.value.activeProfile()?.let { ShotProfile(id = it.id, name = it.name, beanProfile = false) }
                    val op = RecipeEditOp.AddStep(
                        RecipeEditOpAddStepInner(
                            kind = kind,
                            method = view.brew?.method,
                            profile = profile.takeIf { kind == StepKindName.Shot },
                        ),
                    )
                    if (edits.apply(op)) {
                        // The new step lands at the end, its sheet open.
                        edits.state.value?.view?.steps?.firstOrNull { it.id !in before }?.let { edits.openSheet(it.id) }
                    }
                },
            )
        }
        // ── Grinder settings (#861).
        if (shownGrinders.isNotEmpty()) {
            Eyebrow("Grinder settings")
            Note("Sent to the grinder when you pick this recipe. An empty field uses the bag's.")
            shownGrinders.forEach { g -> RecipeGrinderRow(vm, ui, g) }
        }
        // ── Details.
        Eyebrow("Details")
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(enabled = !ro, role = Role.Button) { pickingIcon = true }.testTag("recipe-doc-icon"),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(Modifier.weight(1f)) {
                Text("Icon", style = MaterialTheme.typography.bodyMedium)
                Note("Shown in the picker, on the strip and in History")
            }
            RecipeIcon(view.icon, method, 28)
            Text(recipeIconWords(view.icon), style = MaterialTheme.typography.bodyMedium)
            if (!ro) PhIcon("caret-right", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        CoreTextField(
            value = view.details.drinker.orEmpty(),
            onValueChange = { t -> edits.apply(RecipeEditOp.SetDetails(RecipeEditOpSetDetailsInner(drinker = t.ifBlank { null }, notes = view.details.notes))) },
            label = "For",
            placeholder = "Anyone",
            modifier = Modifier.fillMaxWidth(),
        )
        CoreTextField(
            value = view.details.notes.orEmpty(),
            onValueChange = { t -> edits.apply(RecipeEditOp.SetDetails(RecipeEditOpSetDetailsInner(drinker = view.details.drinker, notes = t.ifBlank { null }))) },
            label = "Notes",
            singleLine = false,
            minLines = 2,
            modifier = Modifier.fillMaxWidth(),
        )
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Favorite", style = MaterialTheme.typography.bodyMedium)
                Note("Favorites lead the picker")
            }
            // A built-in can be a favorite without a copy: its switch acts at once (X108).
            CremaSwitch(
                checked = if (ro) d.id in ui.brewLibrary.favoriteRecipes else view.details.pinRank != null,
                onCheckedChange = { on ->
                    if (ro) vm.toggleRecipeFavorite(d.id)
                    else edits.apply(RecipeEditOp.SetPinned(RecipeEditOpSetPinnedInner(if (on) vm.nextRecipePinRank() else null)))
                },
                modifier = Modifier.testTag("recipe-doc-favorite"),
            )
        }
        view.details.credit?.let { Note(it) }
        if (!ro && !d.isNew) {
            CremaButton(
                onClick = { if (edits.delete()) Unit },
                variant = CremaButtonVariant.Text,
                icon = "trash",
                label = "Delete recipe",
                modifier = Modifier.testTag("recipe-doc-delete"),
            )
        }
    }
    d.sheet?.let { id -> view.steps.firstOrNull { it.id == id } }?.let { step ->
        StepSheet(vm, view, step, onClose = { edits.openSheet(null) })
    }
}

/** What each Steam step of the open recipe would steam for on this DE1, by step id (#856). */
@Composable
internal fun rememberSteamStepTimes(vm: MainViewModel, ui: MainUiState): Map<String, SteamStepTime> {
    val draft by vm.recipeDocEdit.collectAsStateWithLifecycle()
    // The calibration, the flow, the jugs and the machine's own time change it.
    return remember(draft?.doc, ui.steamMilk.view, ui.steamMilk.calibration, ui.containers, ui.qcSteamTimeS) {
        draft?.steamSteps().orEmpty().mapNotNull { (id, json) -> vm.steamMilk.stepPreview(json)?.let { id to it } }.toMap()
    }
}

/**
 * One grinder model's settings in this recipe: its state, and the bag
 * editor's fields. A model Crema can't set has no fields: its kept settings
 * show as a line, with a Clear (X58(3)).
 */
@Composable
private fun RecipeGrinderRow(vm: MainViewModel, ui: MainUiState, g: coffee.crema.core.RecipeGrinderView) {
    val linked = ui.grinders.firstOrNull { it.presetId == g.model && it.deletedAt == null && vm.connectedGrinderRecordId() == it.id }
    val set = { next: String? ->
        vm.recipeDocEdits.apply(RecipeEditOp.SetGrinderSettings(coffee.crema.core.RecipeEditOpSetGrinderSettingsInner(g.model, next)))
    }
    Column(Modifier.fillMaxWidth().testTag("recipe-grinder-settings"), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(g.name, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold))
        val settable = g.settable
        Note(
            when {
                settable == null -> "Crema can't set this grinder · not sent"
                linked != null -> "Connected"
                g.onDevices -> "Not connected"
                else -> "Not on Devices · sent only to a grinder of this model"
            },
        )
        if (settable == null) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(g.summary.orEmpty(), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                CremaButton(
                    onClick = { set(null) },
                    variant = CremaButtonVariant.Text,
                    label = "Clear",
                    modifier = Modifier.testTag("recipe-grinder-clear"),
                )
            }
        } else {
            coffee.crema.ui.beans.BagGrindSettings(
                settings = g.settings.takeUnless { it is kotlinx.serialization.json.JsonNull },
                settable = settable,
                presetId = g.model,
                label = g.name,
                onChange = { next -> set(next?.toString()) },
                presets = linked?.let { vm.grinderPresetsFor(it.id) },
                canUseLive = linked != null,
                live = { vm.grinderSettingsFor(linked?.id) },
                indent = 0.dp,
            )
        }
    }
}

private fun setBrew(change: BrewChange) = RecipeEditOp.SetBrew(RecipeEditOpSetBrewInner(change))

/** "Weigh on": the brew scale or the dose scale, for a recipe with no machine step. */
@Composable
private fun WeighOnRow(on: DeviceRole, enabled: Boolean, onChange: (DeviceRole) -> Unit) {
    Row(
        Modifier.fillMaxWidth().testTag("recipe-doc-weigh-on"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text("Weigh on", style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold))
            Note("For every weight in these steps")
        }
        CremaSegmentedButton(
            options = listOf(SegOption(DeviceRole.CupScale.string, "Brew scale"), SegOption(DeviceRole.DoseScale.string, "Dose scale")),
            value = on.string,
            onChange = { id -> onChange(if (id == DeviceRole.DoseScale.string) DeviceRole.DoseScale else DeviceRole.CupScale) },
            modifier = Modifier.width(208.dp),
            compact = true,
            enabled = enabled,
        )
    }
}

@Composable
private fun StepRow(
    s: StepView,
    /** The line under the label, after its key number. */
    second: String?,
    issues: List<RecipeIssue>,
    readOnly: Boolean,
    first: Boolean,
    last: Boolean,
    index: Int,
    onOpen: () -> Unit,
    onMove: (Int) -> Unit,
    onRemove: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onOpen).padding(vertical = 4.dp).testTag("recipe-doc-step-${s.id}"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("${s.number}", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
        Column(Modifier.weight(1f)) {
            Text(s.label, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis)
            listOfNotNull(s.primary, second).joinToString(" · ").takeIf { it.isNotEmpty() }?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            s.prep?.let { Note(it) }
            issues.forEach { IssueLine(it) }
        }
        if (!readOnly) {
            CremaOverflowMenu(
                listOfNotNull(
                    OverflowItem("arrow-up", "Move up", { onMove(index - 1) }).takeIf { !first },
                    OverflowItem("arrow-down", "Move down", { onMove(index + 1) }).takeIf { !last },
                    OverflowItem("trash", "Remove", onRemove, danger = true),
                ),
            )
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AddStepGroups(view: RecipeEditorView, onAdd: (StepKindName) -> Unit) {
    val add = view.addStep
    Column(verticalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.testTag("recipe-doc-add-step")) {
        Eyebrow("Add a step")
        add.note?.let { Note(it) }
        @Composable
        fun group(title: String, kinds: List<StepKindInfo>) {
            if (kinds.isEmpty()) return
            Text(title, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                kinds.forEach { k ->
                    CremaButton(
                        onClick = { onAdd(k.kind) },
                        variant = CremaButtonVariant.Outlined,
                        label = k.defaultLabel,
                        enabled = add.enabled,
                        modifier = Modifier.testTag("recipe-doc-add-${k.kind.string}"),
                    )
                }
            }
        }
        group("The machine", add.machine)
        group("By hand", add.hand)
    }
}

/**
 * A text field over a core value the core trims (a name, a note). While it
 * has focus it shows what was typed (a trailing space survives, and a fast
 * typist never races the core's answer); unfocused, it follows the core.
 */
@Composable
internal fun CoreTextField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    singleLine: Boolean = true,
    minLines: Int = 1,
) {
    var text by remember { mutableStateOf(value) }
    var focused by remember { mutableStateOf(false) }
    LaunchedEffect(value, focused) { if (!focused && value != text.trim()) text = value }
    CremaTextField(
        value = text,
        onValueChange = { text = it; onValueChange(it) },
        label = label,
        placeholder = placeholder,
        singleLine = singleLine,
        minLines = minLines,
        modifier = modifier.onFocusChanged { focused = it.hasFocus },
    )
}

@Composable
internal fun Note(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun IssueLine(issue: RecipeIssue) {
    val color = when (issue.tier) {
        IssueTier.Info -> MaterialTheme.colorScheme.onSurfaceVariant
        else -> MaterialTheme.colorScheme.error
    }
    Text(issue.text, style = MaterialTheme.typography.bodySmall, color = color, modifier = Modifier.testTag("recipe-doc-issue"))
}

/** Save (off while an issue blocks it) and Cancel; a built-in offers Duplicate to edit. */
@Composable
private fun RecipeDocFooter(vm: MainViewModel, d: RecipeDocDraft, onCancel: () -> Unit, onShare: (() -> Unit)?) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.End),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        onShare?.let { CremaButton(onClick = it, variant = CremaButtonVariant.Text, icon = "share-network", label = "Share…", modifier = Modifier.testTag("recipe-doc-share")) }
        Box(Modifier.weight(1f))
        CremaButton(onClick = onCancel, variant = CremaButtonVariant.Outlined, label = if (d.view.readOnly) "Close" else "Cancel")
        if (d.view.readOnly) {
            CremaButton(onClick = { vm.duplicateRecipeDoc(d.id) }, icon = "copy", label = "Duplicate to edit", modifier = Modifier.testTag("recipe-doc-duplicate"))
        } else {
            CremaButton(
                onClick = { vm.saveRecipeDoc() },
                icon = "check",
                label = "Save recipe",
                enabled = !d.view.blocksSave,
                modifier = Modifier.testTag("recipe-doc-save"),
            )
        }
    }
}

/** Tablet host: a right side sheet over a scrim, for drafts [owner] opened. */
@Composable
fun RecipeDocEditorSheet(vm: MainViewModel, owner: String) {
    val draft by vm.recipeDocEdit.collectAsStateWithLifecycle()
    val d = draft ?: return
    if (d.owner != owner) return
    val confirmLeave = rememberConfirmLeave(dirty = d.dirty, handleBack = false, onLeave = vm.recipeDocEdits::close)
    coffee.crema.ui.brewlog.CoversBrew()
    Dialog(
        onDismissRequest = confirmLeave,
        properties = DialogProperties(usePlatformDefaultWidth = false, dismissOnClickOutside = !d.dirty),
    ) {
        BoxWithConstraints(
            Modifier.fillMaxSize().clickable(enabled = !d.dirty, onClick = confirmLeave),
            contentAlignment = Alignment.CenterEnd,
        ) {
            val sheetWidth = if (maxWidth < EDITOR_SHEET_WIDTH) maxWidth else EDITOR_SHEET_WIDTH
            Surface(
                modifier = Modifier.width(sheetWidth).fillMaxHeight().imePadding().clickable(enabled = false, onClick = {}).testTag("recipe-doc-editor"),
                shape = RoundedCornerShape(topStart = 20.dp, bottomStart = 20.dp),
                color = MaterialTheme.colorScheme.surface,
            ) {
                Column(Modifier.fillMaxSize()) {
                    Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp, top = 14.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Eyebrow("Recipe")
                            Text(d.view.name.ifBlank { suggestedNameText(d.view.suggestedName) }, style = MaterialTheme.typography.titleLarge)
                        }
                        androidx.compose.material3.IconButton(onClick = confirmLeave) { PhIcon("x", sizeDp = 18, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
                    }
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    RecipeDocEditorBody(vm, d, Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 16.dp))
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    RecipeDocFooter(vm, d, onCancel = confirmLeave, onShare = { vm.shareRecipeDoc() }.takeIf { !d.isNew })
                }
            }
        }
    }
}

/** Phone host: the pushed `recipe-edit` route while a draft is open; it pops when the draft goes. */
@Composable
fun RecipeDocEditorScreen(vm: MainViewModel, onBack: () -> Unit) {
    val draft by vm.recipeDocEdit.collectAsStateWithLifecycle()
    val confirmLeave = rememberConfirmLeave(dirty = draft?.dirty == true, onLeave = vm.recipeDocEdits::close)
    val d = draft
    if (d == null) {
        LaunchedEffect(Unit) { onBack() }
        return
    }
    Scaffold(
        topBar = { CremaPhoneBackBar(title = d.view.name.ifBlank { suggestedNameText(d.view.suggestedName) }, subtitle = "Recipe", onBack = confirmLeave) },
        bottomBar = {
            Column(Modifier.imePadding().navigationBarsPadding()) {
                HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                RecipeDocFooter(vm, d, onCancel = confirmLeave, onShare = { vm.shareRecipeDoc() }.takeIf { !d.isNew })
            }
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { inner ->
        Box(Modifier.padding(inner).fillMaxSize().verticalScroll(rememberScrollState()), contentAlignment = Alignment.TopCenter) {
            RecipeDocEditorBody(
                vm, d,
                Modifier.widthIn(max = EDITOR_MAX_WIDTH).fillMaxWidth().padding(horizontal = 20.dp, vertical = 16.dp).testTag("recipe-doc-editor"),
            )
        }
    }
}
