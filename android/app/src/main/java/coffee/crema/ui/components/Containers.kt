package coffee.crema.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.beans.addContainer
import coffee.crema.ble.ScaleBleManager
import coffee.crema.beans.closeWarning
import coffee.crema.beans.containerRows
import coffee.crema.core.Container
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerEdit
import coffee.crema.core.ContainerShape
import coffee.crema.core.ScaleRole
import coffee.crema.core.UsualScale
import coffee.crema.core.VesselChipTap
import coffee.crema.core.VesselLedgerView
import coffee.crema.core.VesselReadout
import coffee.crema.core.ozToGrams
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.convertWeight
import coffee.crema.ui.doseScaleUp
import coffee.crema.ui.otherVessel
import coffee.crema.ui.pickableContainers
import coffee.crema.ui.picksVessels
import coffee.crema.ui.vesselId
import coffee.crema.ui.vesselsHere
import coffee.crema.ui.cupScaleBusy
import coffee.crema.ui.formatWeight
import coffee.crema.ui.rememberVessel
import coffee.crema.ui.theme.JetBrainsMono
import coffee.crema.ui.vessel
import kotlinx.coroutines.delay

/*
 * Containers (#670, designs/containers/containers.html), as on web: the
 * vessel on a weight readout (its chip and line, the long-press picker, what's
 * in it) and the Containers card with its add and edit sheet. The words and
 * numbers are the core's; nothing here sends a tare but the readout's own tap.
 */

// ── On a readout ────────────────────────────────────────────────────────────

/** The vessel chip: the container's name, "or …?" with several matches, "Which container?" with none. */
@Composable
internal fun VesselChip(vessel: VesselReadout, onTap: (() -> Unit)?, modifier: Modifier = Modifier, small: Boolean = false) {
    val scheme = MaterialTheme.colorScheme
    Text(
        vessel.chip,
        style = MaterialTheme.typography.labelSmall.copy(fontSize = if (small) 10.sp else 11.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.sp),
        color = if (vessel.muted) scheme.onSurfaceVariant else scheme.onSurface,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier
            .clip(CircleShape)
            .background(if (vessel.muted) scheme.onSurface.copy(alpha = 0.08f) else scheme.primary.copy(alpha = 0.18f))
            .then(if (onTap != null) Modifier.clickable(role = Role.Button, onClick = onTap) else Modifier)
            .padding(horizontal = if (small) 7.dp else 9.dp, vertical = if (small) 2.dp else 3.dp),
    )
}

/**
 * The line under the number: "262 g in Tall glass", a step's progress bar over
 * it, the over-capacity warning. With something in the vessel it opens the
 * ledger. [lead] is what the readout already says there, before a dot.
 */
@Composable
internal fun VesselLine(
    vessel: VesselReadout,
    onLedger: (() -> Unit)?,
    modifier: Modifier = Modifier,
    lead: String? = null,
    line: String = vessel.line,
    maxLines: Int = 1,
) {
    val warn = warningColor()
    val opens = onLedger?.takeIf { vessel.ledger != null }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(3.dp)) {
        vessel.progress?.let { p ->
            Box(Modifier.fillMaxWidth().height(4.dp).clip(CircleShape).background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.08f))) {
                Box(Modifier.fillMaxWidth(p.coerceIn(0f, 1f)).fillMaxHeight().background(if (vessel.warns) warn else MaterialTheme.colorScheme.primary))
            }
        }
        Text(
            (if (lead != null) "$lead · " else "") + line + if (opens != null) " ›" else "",
            style = MaterialTheme.typography.bodySmall,
            color = if (vessel.warns) warn else MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = maxLines,
            overflow = TextOverflow.Ellipsis,
            modifier = if (opens != null) Modifier.clickable(role = Role.Button, onClickLabel = "What's in it", onClick = opens) else Modifier,
        )
    }
}

/** Which of a readout's sheets is open, and for which scale. */
internal data class VesselSheet(val kind: Kind, val role: ScaleRole) {
    enum class Kind { PICKER, LEDGER }
}

/** [role]'s scale is connected: on a remote, the hub's. */
internal fun MainUiState.scaleUp(role: ScaleRole): Boolean = when {
    role != ScaleRole.Dose -> scaleState == ScaleBleManager.State.READY
    vesselsHere -> doseScale.link == ScaleBleManager.State.READY
    else -> doseScaleUp
}

/**
 * A screen's open vessel sheet. It closes when a shot or hot water starts
 * (never over Stop), and the picker when its scale drops: what's on it when
 * it's back isn't known. Closed for good: it doesn't come back by itself.
 */
@Composable
internal fun rememberVesselSheet(ui: MainUiState): VesselSheetState {
    val state = remember { VesselSheetState() }
    state.allowed = { s -> !ui.cupScaleBusy && (s.kind == VesselSheet.Kind.LEDGER || ui.scaleUp(s.role) && ui.picksVessels) }
    val sheet = state.sheet
    if (sheet != null && !state.allowed(sheet)) LaunchedEffect(sheet) { state.sheet = null }
    return state
}

internal class VesselSheetState {
    var sheet by mutableStateOf<VesselSheet?>(null)
    internal var allowed: (VesselSheet) -> Boolean = { true }

    /** The sheet to draw. */
    val shown: VesselSheet? get() = sheet?.takeIf(allowed)

    fun open(kind: VesselSheet.Kind, role: ScaleRole) {
        sheet = VesselSheet(kind, role).takeIf(allowed)
    }
}

/** A tap on the chip: the one other match, or the picker. Nothing while its scale is away. */
internal fun onVesselChip(vm: MainViewModel, ui: MainUiState, role: ScaleRole, vessel: VesselReadout?, openPicker: () -> Unit) {
    if (!ui.scaleUp(role)) return
    val other = ui.otherVessel(vm.live.value, role)
    if (vessel?.chipTap == VesselChipTap.Switch && other != null) vm.pickContainer(role, other) else openPicker()
}

/**
 * A weight readout's two sheets: the long-press picker and the ledger of what
 * went into the vessel. Picking tells the core only; "Tare now" is the
 * readout's own tap ([onTare]).
 */
@Composable
internal fun VesselSheets(
    vm: MainViewModel,
    ui: MainUiState,
    sheet: VesselSheet?,
    onTare: (ScaleRole) -> Unit,
    onEdit: () -> Unit,
    onClose: () -> Unit,
    /** "Tare now" can be tapped for this scale. */
    canTare: (ScaleRole) -> Boolean = ui::scaleUp,
) {
    val role = sheet?.role ?: return
    when (sheet.kind) {
        VesselSheet.Kind.PICKER -> LiveReadouts(vm.live) { live ->
            ContainerBottomSheet(onClose) {
                VesselPicker(
                    ui = ui,
                    role = role,
                    activeId = ui.vesselId(live, role),
                    canTare = canTare(role),
                    onPick = { vm.pickContainer(role, it); onClose() },
                    onTare = { onTare(role); onClose() },
                    // The hub's containers are edited there.
                    onEdit = { onClose(); onEdit() }.takeIf { ui.vesselsHere },
                )
            }
        }
        VesselSheet.Kind.LEDGER -> LiveReadouts(vm.live) { live ->
            // Gone with the vessel: nothing to show.
            val ledger = rememberVessel(ui, live, role)?.ledger
            if (ledger != null) ContainerBottomSheet(onClose) { VesselLedger(ledger) }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ContainerBottomSheet(onClose: () -> Unit, content: @Composable () -> Unit) {
    coffee.crema.ui.brewlog.CoversBrew()
    ModalBottomSheet(onDismissRequest = onClose, containerColor = MaterialTheme.colorScheme.surfaceContainerHigh) {
        Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 20.dp)) { content() }
    }
}

/** The containers looked for on [role]'s scale, then Tare now, No container and Edit containers…. */
@Composable
internal fun VesselPicker(
    ui: MainUiState,
    role: ScaleRole,
    activeId: String?,
    canTare: Boolean,
    onPick: (String?) -> Unit,
    onTare: () -> Unit,
    onEdit: (() -> Unit)?,
) {
    val containers = ui.pickableContainers
    val rows = remember(containers, ui.weightUnit, role) { containerRows(containers, ui.weightUnit, role) }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
        Text("Which container?", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(start = 12.dp, bottom = 8.dp))
        for (row in rows) {
            PickerRow(row.name, { onPick(row.id) }, selected = row.id == activeId, weight = row.weight)
        }
        if (rows.isNotEmpty()) HorizontalDivider(Modifier.padding(vertical = 6.dp), color = MaterialTheme.colorScheme.outlineVariant)
        PickerRow("Tare now", onTare, enabled = canTare)
        PickerRow("No container", { onPick(null) })
        if (onEdit != null) PickerRow("Edit containers…", onEdit)
    }
}

@Composable
private fun PickerRow(label: String, onClick: () -> Unit, selected: Boolean = false, weight: String? = null, enabled: Boolean = true) {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(if (selected) MaterialTheme.colorScheme.primary.copy(alpha = 0.18f) else Color.Transparent)
            .then(
                // Only a container is a choice that stays on.
                if (weight != null) Modifier.selectable(selected = selected, role = Role.RadioButton, onClick = onClick)
                else Modifier.clickable(enabled = enabled, role = Role.Button, onClick = onClick),
            )
            .alpha(if (enabled) 1f else 0.38f)
            .heightIn(min = 48.dp)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge.copy(fontSize = 15.sp, fontWeight = FontWeight.Medium), modifier = Modifier.weight(1f))
        if (selected) PhIcon("check", sizeDp = 18, tint = MaterialTheme.colorScheme.primary, contentDescription = null)
        if (weight != null) MonoText(weight, 13)
    }
}

@Composable
private fun MonoText(text: String, size: Int) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall.copy(fontFamily = JetBrainsMono, fontSize = size.sp, fontFeatureSettings = "tnum"),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
    )
}

/** What's in the vessel: a picture of it, one row per addition, its empty weight. */
@Composable
internal fun VesselLedger(ledger: VesselLedgerView) {
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Column {
            Text(ledger.title, style = MaterialTheme.typography.titleMedium)
            ledger.total?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(18.dp)) {
            val glass = RoundedCornerShape(bottomStart = 14.dp, bottomEnd = 14.dp)
            Column(
                Modifier.size(width = 72.dp, height = 120.dp).clip(glass).border(2.dp, MaterialTheme.colorScheme.outline, glass),
            ) {
                // The first addition at the bottom.
                for (row in ledger.rows.asReversed()) {
                    if (row.share > 0f) Box(Modifier.fillMaxWidth().weight(row.share).background(contentsColor(row.contents)))
                }
            }
            Column(Modifier.weight(1f)) {
                ledger.rows.forEachIndexed { i, row ->
                    if (i > 0) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text(row.label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                        MonoText(row.weight, 13)
                    }
                }
            }
        }
        MonoText(ledger.empty, 12)
    }
}

@Composable
private fun contentsColor(contents: String): Color = when (contents) {
    "ice", "water" -> Color(0xFF9FC3D9)
    "beverage" -> Color(0xFF6B3E22)
    "milk" -> Color(0xFFEDE3D2)
    else -> MaterialTheme.colorScheme.primary.copy(alpha = 0.45f)
}

// ── Devices › Scale › Containers ────────────────────────────────────────────

/** A container's shape, as the approved drawing has it. Only an icon. */
@Composable
internal fun ContainerIcon(shape: ContainerShape, size: Dp, tint: Color, modifier: Modifier = Modifier) {
    val paths = remember(shape) { shapePaths(shape).map { (d, w) -> PathParser().parsePathString(d).toPath() to w } }
    Canvas(modifier.size(size)) {
        scale(this.size.width / 24f, pivot = androidx.compose.ui.geometry.Offset.Zero) {
            for ((path, width) in paths) drawPath(path, tint, style = Stroke(width, cap = StrokeCap.Round, join = StrokeJoin.Round))
            if (shape == ContainerShape.DoseCup || shape == ContainerShape.Portafilter) {
                drawCircle(tint, 1.2f, androidx.compose.ui.geometry.Offset(10f, 7f))
                drawCircle(tint, 1.2f, androidx.compose.ui.geometry.Offset(13.5f, 6.4f))
            }
        }
    }
}

private fun shapePaths(shape: ContainerShape): List<Pair<String, Float>> = when (shape) {
    ContainerShape.DoseCup, ContainerShape.Portafilter -> listOf("M6 9h12l-1.5 9h-9z" to 1.8f)
    ContainerShape.Jug -> listOf("M7 5h9l-1 3 2 11H6L8 8zM16 5l3 1" to 1.8f)
    ContainerShape.Glass -> listOf("M7 4h10l-1.5 16h-7z" to 1.8f, "M8 9h8" to 1.4f)
    ContainerShape.Server -> listOf("M6 10c0-2 2-3 6-3s6 1 6 3v7a3 3 0 0 1-3 3H9a3 3 0 0 1-3-3z" to 1.8f, "M8 4h8l-2 3h-4z" to 1.6f)
    ContainerShape.Bowl -> listOf("M4 11h16a8 8 0 0 1-16 0z" to 1.8f)
    ContainerShape.Mug, ContainerShape.Cup, ContainerShape.Other ->
        listOf("M6 8h10v5a5 5 0 0 1-5 5 5 5 0 0 1-5-5zM16 10h1.5a2 2 0 0 1 0 4H16" to 1.8f)
}

/** The stored containers, each with its scale, usual contents and capacity, and Add and Edit. */
@Composable
internal fun ContainersCard(ui: MainUiState, onAdd: () -> Unit, onEdit: (Container) -> Unit, modifier: Modifier = Modifier) {
    val rows = remember(ui.containers, ui.weightUnit) { containerRows(ui.containers, ui.weightUnit) }
    CremaCard(modifier.fillMaxWidth(), shape = RoundedCornerShape(20.dp)) {
        Row(
            Modifier.fillMaxWidth().padding(start = 18.dp, end = 12.dp, top = 10.dp, bottom = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "Containers" + if (rows.isNotEmpty()) " · ${rows.size}" else "",
                style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold),
                modifier = Modifier.weight(1f),
            )
            CremaButton(onClick = onAdd, variant = CremaButtonVariant.Tonal, icon = "plus", label = "Add container")
        }
        for (row in rows) {
            val c = ui.containers.firstOrNull { it.id == row.id } ?: continue
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            Row(
                Modifier.fillMaxWidth().padding(start = 18.dp, end = 12.dp, top = 10.dp, bottom = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Box(
                    Modifier.size(40.dp).clip(RoundedCornerShape(12.dp)).background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f)),
                    contentAlignment = Alignment.Center,
                ) { ContainerIcon(c.shape, 20.dp, MaterialTheme.colorScheme.primary) }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(row.name, style = MaterialTheme.typography.bodyLarge.copy(fontSize = 15.sp, fontWeight = FontWeight.Medium))
                    Text(row.sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                MonoText(row.weight, 13)
                CremaButton(
                    onClick = { onEdit(c) },
                    variant = CremaButtonVariant.Outlined,
                    label = "Edit",
                    modifier = Modifier.semantics { contentDescription = "Edit ${row.name}" },
                )
            }
        }
    }
}

/** The add or edit sheet over [start] (null adds), wired to the scales. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ContainerSheet(vm: MainViewModel, ui: MainUiState, start: Container?, wide: Boolean, onClose: () -> Unit) {
    coffee.crema.ui.brewlog.CoversBrew()
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        sheetMaxWidth = if (wide) 640.dp else BottomSheetDefaults.SheetMaxWidth,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        val ready = ScaleBleManager.State.READY
        ContainerForm(
            start = start,
            library = ui.containers,
            unit = ui.weightUnit,
            cupScale = (ui.scaleName ?: "the scale").takeIf { ui.scaleState == ready },
            doseScale = (ui.doseScale.rememberedName ?: "the scale").takeIf { ui.doseScale.link == ready },
            steadyG = vm::steadyWeightG,
            onSave = { draft -> vm.saveContainer(start?.id, draft) },
            onDelete = { start?.let { vm.deleteContainer(it.id) } },
            onClose = onClose,
            modifier = Modifier.fillMaxWidth().imePadding().padding(horizontal = 16.dp).padding(bottom = 16.dp),
        )
    }
}

private val CONTAINER_SHAPES = listOf(
    ContainerShape.DoseCup to "Dosing cup", ContainerShape.Portafilter to "Portafilter", ContainerShape.Jug to "Jug",
    ContainerShape.Mug to "Mug", ContainerShape.Cup to "Cup", ContainerShape.Glass to "Glass",
    ContainerShape.Server to "Server", ContainerShape.Bowl to "Bowl", ContainerShape.Other to "Other",
)

private val USUAL_SCALES = listOf(UsualScale.Dose to "Dose scale", UsualScale.Cup to "Cup scale", UsualScale.Any to "Either")

private enum class Holds(val label: String, val wire: String? = null) {
    NONE("Nothing set"), COFFEE("Coffee", "beverage"), BEANS("Beans", "dose"), MILK("Milk", "milk"), WATER("Water", "water"), OTHER("Other…")
}

/** A typed weight in grams, or null when it isn't one. */
private fun gramsOf(text: String, unit: String): Float? =
    text.trim().replace(',', '.').toFloatOrNull()?.takeIf { it.isFinite() }?.let { if (unit == "oz") ozToGrams(it) else it }

/**
 * One column of settings rows. A steady reading fills Empty weight until it's
 * typed over. A weight close to another container's warns; saving is allowed.
 * What can't be saved is the core's to say ([onSave] gives the reason).
 * Delete is in Edit, and leaves a tombstone.
 */
@Composable
internal fun ContainerForm(
    start: Container?,
    library: List<Container>,
    unit: String,
    /** The cup scale's name while it's connected, else null. */
    cupScale: String?,
    /** The dose scale's name while it's connected, else null. */
    doseScale: String?,
    steadyG: (ScaleRole) -> Float?,
    onSave: (ContainerDraft) -> String?,
    onDelete: () -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val typed = { g: Float? -> g?.let { convertWeight(it, unit).value }.orEmpty() }
    // What the user typed as the empty weight; null follows the scale.
    var weightText by remember { mutableStateOf(start?.let { typed(it.emptyG) }) }
    var name by remember { mutableStateOf(start?.name.orEmpty()) }
    var shape by remember { mutableStateOf(start?.shape ?: ContainerShape.Cup) }
    // Null: the shape's own default.
    var usualScale by remember { mutableStateOf(start?.usualScale) }
    var holds by remember {
        mutableStateOf(Holds.entries.firstOrNull { it != Holds.OTHER && it.wire == start?.usualContents } ?: Holds.OTHER)
    }
    var otherContents by remember { mutableStateOf(start?.usualContents.takeIf { holds == Holds.OTHER }.orEmpty()) }
    var capacityText by remember { mutableStateOf(typed(start?.capacityG)) }
    var refused by remember { mutableStateOf<String?>(null) }

    // The core's default scale for the shape, read off a container it makes.
    val defaultScale = remember(shape) {
        (runCatching { addContainer(ContainerDraft(name = "x", emptyG = 1f, shape = shape), 0) }.getOrNull() as? ContainerEdit.Saved)
            ?.details?.usualScale ?: UsualScale.Cup
    }
    val onScale = usualScale ?: defaultScale

    // The steady reading: from the scale it's usually on, or the one that's connected.
    val up = { role: ScaleRole -> if (role == ScaleRole.Dose) doseScale else cupScale }
    val source = (if (onScale == UsualScale.Dose) listOf(ScaleRole.Dose, ScaleRole.Cup) else listOf(ScaleRole.Cup, ScaleRole.Dose))
        .firstOrNull { up(it) != null }
    var steady by remember(source) { mutableStateOf<Float?>(null) }
    LaunchedEffect(source) {
        // Asked on a clock, not on a reading: a steady scale repeats the same one.
        while (source != null) {
            steady = steadyG(source)?.takeIf { it >= 1f }
            delay(STEADY_POLL_MS)
        }
    }
    val steadyNow = steady
    val text = weightText
    val follows = text.isNullOrBlank()
    val emptyG = when {
        // Untouched in Edit: the stored grams, not what the unit rounds them to.
        start != null && text == typed(start.emptyG) -> start.emptyG
        follows -> steadyNow
        else -> gramsOf(text.orEmpty(), unit)
    } ?: 0f
    val capacityG = if (start?.capacityG != null && capacityText == typed(start.capacityG)) start.capacityG
    else gramsOf(capacityText, unit)?.takeIf { it > 0f }
    val contents = if (holds == Holds.OTHER) otherContents.trim().ifEmpty { null } else holds.wire
    val draft = ContainerDraft(name = name, emptyG = emptyG, capacityG = capacityG, shape = shape, usualScale = onScale, usualContents = contents)
    val warning = remember(draft, library) {
        if (draft.emptyG <= 0f) null else runCatching {
            closeWarning(
                Container(
                    id = start?.id.orEmpty(), name = draft.name, emptyG = draft.emptyG, capacityG = draft.capacityG, shape = draft.shape,
                    usualScale = onScale, usualContents = draft.usualContents, createdAt = 0, updatedAt = 0,
                ),
                library,
            )
        }.getOrNull()
    }

    Column(modifier) {
        Text(if (start != null) "Edit container" else "Add container", style = MaterialTheme.typography.headlineSmall.copy(fontSize = 21.sp))
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
            FormRow(
                "Empty weight",
                when {
                    steadyNow != null && source != null -> "${formatWeight(steadyNow, unit)} steady on ${up(source)}. Put it on empty."
                    source != null -> "Put it on empty, or type it."
                    else -> "Type it, or connect a scale and put it on empty."
                },
            ) { WeightField("Empty weight", if (follows) typed(steadyNow) else text.orEmpty(), unit) { weightText = it } }
            FormRow("Name") {
                CremaTextField(name, { name = it }, Modifier.width(200.dp), fieldName = "Name")
            }
            FormRow("Shape", "Only the icon. It never changes what Crema does.", stacked = true) {
                WrapSegment(CONTAINER_SHAPES, shape) { shape = it }
            }
            FormRow("Usually on", "Where Crema looks for it.", stacked = true) {
                WrapSegment(USUAL_SCALES, onScale) { usualScale = it }
            }
            FormRow("Usually holds", "Used only when no recipe step says what you're weighing.", stacked = true) {
                WrapSegment(Holds.entries.map { it to it.label }, holds) { holds = it }
                if (holds == Holds.OTHER) {
                    CremaTextField(otherContents, { otherContents = it }, Modifier.fillMaxWidth(), fieldName = "What it usually holds")
                }
            }
            FormRow("Holds up to", "Optional. Warns when you overfill.", last = start == null) {
                WeightField("Holds up to", capacityText, unit) { capacityText = it }
            }
            if (start != null) {
                FormRow(
                    "Delete ${start.name}",
                    "If it's on a scale now, it's cleared. Backups keep a note that it was deleted, so restores don't bring it back.",
                    last = true,
                ) { CremaButton(onClick = { onDelete(); onClose() }, variant = CremaButtonVariant.Outlined, danger = true, label = "Delete") }
            }
        }
        // Pinned with Save, so neither is under the fold.
        warning?.let {
            Text(
                it,
                style = MaterialTheme.typography.bodySmall.copy(fontSize = 13.sp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.fillMaxWidth().padding(top = 8.dp).clip(RoundedCornerShape(12.dp))
                    .background(warningColor().copy(alpha = 0.1f)).padding(horizontal = 12.dp, vertical = 10.dp),
            )
        }
        refused?.let {
            Text(it, style = MaterialTheme.typography.bodySmall.copy(fontSize = 13.sp), color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(top = 8.dp))
        }
        Row(Modifier.fillMaxWidth().padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            CremaButton(onClick = onClose, variant = CremaButtonVariant.Outlined, label = "Cancel")
            CremaButton(
                onClick = {
                    refused = onSave(draft)
                    if (refused == null) onClose()
                },
                label = "Save",
            )
        }
    }
}

private const val STEADY_POLL_MS = 200L

@Composable
private fun FormRow(title: String, sub: String? = null, stacked: Boolean = false, last: Boolean = false, control: @Composable () -> Unit) {
    val words: @Composable (Modifier) -> Unit = { m ->
        Column(m) {
            Text(title, style = MaterialTheme.typography.bodyLarge.copy(fontSize = 15.sp, fontWeight = FontWeight.Medium))
            if (sub != null) Text(sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    if (stacked) {
        Column(Modifier.fillMaxWidth().padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) { words(Modifier); control() }
    } else {
        Row(Modifier.fillMaxWidth().padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            words(Modifier.weight(1f))
            Spacer(Modifier.width(16.dp))
            control()
        }
    }
    if (!last) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
}

@Composable
private fun WeightField(label: String, value: String, unit: String, onChange: (String) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        CremaTextField(
            value, onChange, Modifier.width(96.dp), fieldName = label,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
        )
        MonoText(if (unit == "oz") "oz" else "g", 14)
    }
}

/** A single choice among [options], wrapping to the width it has. */
@Composable
private fun <T> WrapSegment(options: List<Pair<T, String>>, value: T, onChange: (T) -> Unit) {
    FlowRow(
        Modifier.clip(RoundedCornerShape(22.dp)).background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f)).padding(3.dp),
    ) {
        for ((option, label) in options) {
            val on = option == value
            Box(
                Modifier
                    .clip(CircleShape)
                    .background(if (on) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
                    .selectable(selected = on, role = Role.RadioButton, onClick = { onChange(option) })
                    .heightIn(min = 40.dp)
                    .padding(horizontal = 14.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    style = MaterialTheme.typography.labelLarge.copy(fontSize = 13.sp),
                    color = if (on) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}
