package coffee.crema.ui.components

import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.core.FlowCalMachine
import coffee.crema.core.FlowCalMode
import coffee.crema.core.FlowCalProfileView
import coffee.crema.core.FlowCalStatus
import coffee.crema.core.FlowCalTone
import coffee.crema.core.FlowCalView
import coffee.crema.core.RetentionView
import coffee.crema.ui.FlowCalController
import coffee.crema.ui.FlowCalText
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import kotlin.math.roundToInt

/** The amber the spec's attention states use (the Brew banners' warning). */
@Composable
private fun amber(): Color = CremaTheme.freshness.ok

@Composable
private fun toneColor(tone: FlowCalTone?): Color = when (tone) {
    FlowCalTone.Copper -> MaterialTheme.colorScheme.primary
    FlowCalTone.Green -> CremaTheme.freshness.best
    FlowCalTone.Amber -> amber()
    FlowCalTone.Plain, null -> MaterialTheme.colorScheme.onSurfaceVariant
}

private val mono = TextStyle(fontFamily = JetBrainsMono, fontSize = 13.sp, fontFeatureSettings = "tnum")

/**
 * Settings ▸ Brew defaults' "Weight estimate model" row (#675, §9.6.8),
 * below "Stop on estimated weight without a scale": the core's words and its
 * Use defaults / Learn again button, dimmed where it can't act (a remote, no
 * ledger). Nothing before the core has a view.
 */
@Composable
internal fun RetentionRow(
    view: RetentionView?,
    onUseDefaults: () -> Unit,
    onLearnAgain: () -> Unit,
    /** "Change on ‹hub›": a remote shows the hub's model (#747), never changes it. */
    remoteNote: String? = null,
) {
    view ?: return
    val row = if (view.machine == FlowCalMachine.Remote && remoteNote != null) "${view.row}\n$remoteNote" else view.row
    CremaSettingsRow("Weight estimate model", row) {
        CremaButton(
            onClick = { if (view.useDefaults) onLearnAgain() else onUseDefaults() },
            variant = CremaButtonVariant.Outlined,
            enabled = view.buttonEnabled,
            label = view.button,
            modifier = Modifier.testTag("retention-button"),
        )
    }
}

/**
 * Settings ▸ Calibration ▸ Flow calibration's rows (#674, §9.4): the Auto
 * switch, the Machine default ([machineDefault], which keeps its
 * type-to-confirm) and "On the machine now". The caller puts them in its
 * group (tablet `SetGroup`, phone `SettingsGroup`).
 */
@Composable
internal fun FlowCalMachineRows(
    flow: FlowCalController.Ui,
    connected: Boolean,
    scaleConnected: Boolean,
    gate: RowGate,
    onSwitch: (Boolean) -> Unit,
    /** "Change on ‹hub›": a remote shows no values of its own. */
    remoteNote: String,
    machineDefault: @Composable () -> Unit,
) {
    val view = flow.view
    if (view?.machine == FlowCalMachine.Remote) {
        // A remote's own state isn't the hub's: nothing to show until the hub
        // sends its view.
        CremaSettingsRow("Auto flow calibration", remoteNote, last = true, gate = gate) {}
        return
    }
    val ready = view?.machine == FlowCalMachine.Ready
    val sub = buildString {
        append(view?.copy?.machineLine ?: "")
        view?.copy?.suggestionsLine?.let { append("\n").append(it) }
    }.ifEmpty { null }
    CremaSettingsRow("Auto flow calibration", sub, needsConnection = !connected, gate = gate) {
        CremaSwitch(
            checked = view?.switchOn == true,
            onCheckedChange = onSwitch,
            enabled = connected && ready && gate.editable,
            modifier = Modifier.testTag("flow-cal-switch"),
        )
    }
    machineDefault()
    CremaSettingsRow("On the machine now", "What the DE1 reports, for the active profile.", last = true) {
        Text(FlowCalText.times(view?.readBack), style = mono, color = MaterialTheme.colorScheme.onSurface)
    }
}

/**
 * The PROFILES group's rows (§9.4): each profile's state and value; a tap
 * opens its sheet. "Set a value for another profile" picks from [library].
 */
@Composable
internal fun FlowCalProfileRows(
    flow: FlowCalController.Ui,
    library: List<Pair<String, String>>,
    nameOf: (String) -> String,
    onOpen: (String) -> Unit,
) {
    val view = flow.view ?: return
    if (view.machine != FlowCalMachine.Ready) return
    val rows = view.profiles.filter { it.status !is FlowCalStatus.Unavailable }
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        if (rows.isEmpty()) {
            Text(
                "Profiles appear here once you've pulled a shot with them.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(vertical = 8.dp),
            )
        }
        val text = { raw: String -> FlowCalText.fill(raw, nameOf) }
        for (p in rows) FlowCalProfileRow(p, nameOf(p.profileId), text) { onOpen(p.profileId) }
        var picking by remember { mutableStateOf(false) }
        if (picking) {
            CremaSettingsSelectList(library) { id ->
                picking = false
                onOpen(id)
            }
        } else {
            CremaButton(
                onClick = { picking = true },
                variant = CremaButtonVariant.Text,
                label = "+ Set a value for another profile",
                modifier = Modifier.testTag("flow-cal-add"),
            )
        }
        Text(
            "Calibration belongs to this DE1 and is never shared with a profile.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun CremaSettingsSelectList(options: List<Pair<String, String>>, onPick: (String) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        for ((id, name) in options) {
            Text(
                name,
                modifier = Modifier.fillMaxWidth().clickable { onPick(id) }.padding(vertical = 8.dp),
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

@Composable
private fun FlowCalProfileRow(p: FlowCalProfileView, name: String, text: (String) -> String, onClick: () -> Unit) {
    val c = p.copy
    val flag = c?.flag
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(vertical = 10.dp).testTag("flow-cal-row"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(name, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(c?.dot ?: "", color = toneColor(c?.tone), style = MaterialTheme.typography.bodySmall)
                Text(
                    text(c?.row ?: "") + (flag?.let { " \u00b7 $it" } ?: ""),
                    style = MaterialTheme.typography.bodySmall,
                    color = if (c?.tone == FlowCalTone.Amber || flag != null) amber() else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        Text(
            FlowCalText.times(p.value) + " \u203a",
            style = mono,
            color = if (p.unusuallyHigh) amber() else MaterialTheme.colorScheme.onSurface,
        )
    }
}

/**
 * The Brew chip on the Flow readout (§9.6.2). Hidden for "Machine default";
 * a tap at rest opens the active profile's sheet; during a shot it shows the
 * shot's multiplier and does nothing.
 */
@Composable
fun FlowCalChip(view: FlowCalView?, compact: Boolean, onOpen: (String) -> Unit) {
    val chip = view?.copy?.chip ?: return
    val id = view.activeProfileId
    val color = if (chip.amber) amber() else MaterialTheme.colorScheme.onSurfaceVariant
    Text(
        if (compact) chip.compact else chip.full,
        style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp, fontFeatureSettings = "tnum"),
        color = color,
        maxLines = 1,
        modifier = Modifier
            .border(1.dp, color.copy(alpha = 0.4f), RoundedCornerShape(50))
            .then(if (chip.tappable && id != null) Modifier.clickable { onOpen(id) } else Modifier)
            .padding(horizontal = 6.dp, vertical = 2.dp)
            .semantics { contentDescription = chip.description }
            .testTag("flow-cal-chip"),
    )
}

/** The Brew status card's detail for flow calibration, or null. */
fun flowCalStatusDetail(view: FlowCalView?): String? = view?.copy?.statusCard

/** The confirm flow calibration asks for (turn on, relearn), if any. */
@Composable
internal fun FlowCalConfirmHost(flow: FlowCalController.Ui, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    val c = flow.confirm ?: return
    CremaConfirmDialog(
        title = c.title,
        body = c.body,
        onConfirm = onConfirm,
        onDismiss = onDismiss,
        confirmLabel = c.confirmLabel,
    )
}

/**
 * The profile flow sheet (§9.6.1): Auto | Fixed (Machine default | Fixed with
 * the switch off), history with Undo on the newest, Relearn, the
 * outside-change and "didn't take" cards. Read-only during a shot and on a
 * remote ([remoteNote] says where to change it).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun FlowCalSheet(
    flow: FlowCalController.Ui,
    nameOf: (String) -> String,
    remoteNote: String,
    controller: FlowCalActions,
) {
    val id = flow.sheet ?: return
    val view = flow.view ?: return
    val p = view.profiles.firstOrNull { it.profileId == id }
    val name = nameOf(id)
    val active = view.activeProfileId == id
    val locked = view.inShot || view.remote
    val isFixed = p?.mode == FlowCalMode.Fixed
    var editingFixed by remember(id) { mutableStateOf(false) }
    val seed = ((p?.fixed ?: p?.value ?: view.machineDefault ?: 1000u).toInt()) / 1000.0
    var draft by remember(id) { mutableStateOf(seed) }
    val showFixed = isFixed || editingFixed
    val fixedMin = view.fixedMin.toInt() / 1000.0
    val fixedMax = view.fixedMax.toInt() / 1000.0

    coffee.crema.ui.brewlog.CoversBrew()
    ModalBottomSheet(
        onDismissRequest = controller::close,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        modifier = Modifier.testTag("flow-cal-sheet"),
    ) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 24.dp).navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Eyebrow("Flow calibration")
            Text(name, style = MaterialTheme.typography.titleLarge)
            val c = p?.copy
            val mc = view.copy
            val text = { raw: String? -> raw?.let { FlowCalText.fill(it, nameOf) } ?: "" }
            Text(
                if (active) FlowCalText.times(view.readBack) else FlowCalText.times(p?.value),
                style = TextStyle(fontFamily = JetBrainsMono, fontSize = 32.sp),
                color = if (c?.tone == FlowCalTone.Amber || p?.unusuallyHigh == true) amber() else MaterialTheme.colorScheme.onSurface,
            )
            if (c != null) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.testTag("flow-cal-sheet-status")) {
                    Text(c.dot, color = toneColor(c.tone))
                    Text(text(c.row), style = MaterialTheme.typography.bodyMedium)
                }
                c.flag?.let { Text(it, color = amber(), style = MaterialTheme.typography.bodySmall) }
            }
            if (locked) {
                Text(
                    if (view.remote) remoteNote else mc?.inShotNote ?: "",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.testTag("flow-cal-locked"),
                )
            }
            if (p?.mode != FlowCalMode.Ineligible) {
                CremaSegmentedButton(
                    options = listOf(SegOption("left", mc?.leftChoice ?: "Auto"), SegOption("fixed", "Fixed")),
                    value = if (showFixed) "fixed" else "left",
                    enabled = !locked,
                    onChange = { v ->
                        if (v == "fixed") {
                            editingFixed = true
                        } else {
                            editingFixed = false
                            if (isFixed) controller.setFixed(id, null)
                        }
                    },
                )
            }
            if (showFixed) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CremaStepper(
                        value = draft, unit = "×", step = 0.01, min = fixedMin, max = fixedMax,
                        fmt = { String.format(java.util.Locale.ROOT, "%.2f", it) },
                        style = CremaStepperStyle.Bare,
                        onChange = { draft = it },
                    )
                    val milli = (draft * 1000).roundToInt().toUInt()
                    CremaButton(
                        onClick = {
                            controller.setFixed(id, draft.toFloat())
                            editingFixed = false
                        },
                        enabled = !locked && !(isFixed && p.fixed == milli),
                        label = "Apply",
                    )
                }
            }
            val notApplied = view.notApplied
            val attention = view.attention
            when {
                notApplied != null && active -> FlowCalCard(Modifier.testTag("flow-cal-not-applied")) {
                    Text("The value didn't take", fontWeight = FontWeight.SemiBold)
                    Text(text(mc?.notApplied), style = MaterialTheme.typography.bodySmall)
                    CremaButton(onClick = controller::tryAgain, variant = CremaButtonVariant.Outlined, enabled = !locked, label = "Try again")
                }
                attention != null && (attention.profileId == id || (active && attention.profileId == null)) ->
                    FlowCalCard(Modifier.testTag("flow-cal-attention")) {
                        Text("▲ The machine's value changed outside Crema", fontWeight = FontWeight.SemiBold)
                        Text(text(mc?.attention), style = MaterialTheme.typography.bodySmall)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            mc?.attentionUse?.let {
                                CremaButton(
                                    onClick = { controller.resolveAttention(false) },
                                    variant = CremaButtonVariant.Outlined,
                                    enabled = !locked,
                                    label = it,
                                )
                            }
                            CremaButton(
                                onClick = { controller.resolveAttention(true) },
                                variant = CremaButtonVariant.Outlined,
                                enabled = !locked,
                                label = mc?.attentionKeep ?: "Keep",
                            )
                        }
                    }
                else -> c?.stateBlock?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
            }
            Eyebrow("History")
            val history = c?.history.orEmpty()
            if (history.isEmpty()) {
                Text("No changes yet.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            history.forEachIndexed { i, e ->
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.testTag("flow-cal-history")) {
                    Text(text(e), style = TextStyle(fontFamily = JetBrainsMono, fontSize = 12.sp), modifier = Modifier.weight(1f))
                    if (i == 0) {
                        CremaButton(onClick = { controller.undo(id) }, variant = CremaButtonVariant.Text, enabled = !locked, label = "Undo")
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (p?.mode == FlowCalMode.Auto) {
                    CremaButton(onClick = { controller.relearn(id) }, variant = CremaButtonVariant.Outlined, enabled = !locked, label = "Relearn")
                }
                val remembered = p?.fixed
                val useFixed = c?.useFixed
                if (useFixed != null && remembered != null) {
                    CremaButton(
                        onClick = { controller.setFixed(id, remembered.toInt() / 1000f) },
                        variant = CremaButtonVariant.Outlined,
                        enabled = !locked,
                        label = useFixed,
                    )
                }
            }
            Text(mc?.footnote ?: "", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun FlowCalCard(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val tone = amber()
    Surface(
        shape = RoundedCornerShape(8.dp),
        color = tone.copy(alpha = 0.12f),
        modifier = modifier.fillMaxWidth().border(1.dp, tone.copy(alpha = 0.35f), RoundedCornerShape(8.dp)),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { content() }
    }
}

/** What the sheet asks of the controller (a seam for tests). */
interface FlowCalActions {
    fun close()
    fun setFixed(profileId: String, multiplier: Float?)
    fun undo(profileId: String?)
    fun relearn(profileId: String)
    fun resolveAttention(keep: Boolean)
    fun tryAgain()
}

/**
 * The shot-detail flow line (§9.6.6): "Flow ×1.06 auto · Counted toward
 * calibration (3 of 5)"; a tap opens the profile's sheet when there is one.
 * Then the shot's suggestion card, if it carries one.
 */
@Composable
fun FlowCalShotLine(
    base: String,
    suffix: String,
    profileId: String?,
    card: FlowCalProfileView?,
    remote: Boolean,
    onOpen: (String) -> Unit,
    onTurnOn: () -> Unit,
    onNotNow: (String) -> Unit,
    style: TextStyle,
    color: Color,
) {
    Text(
        base + suffix,
        style = style,
        color = color,
        modifier = Modifier
            .then(if (profileId != null) Modifier.clickable { onOpen(profileId) } else Modifier)
            .testTag("flow-multiplier"),
    )
    val cardText = card?.copy?.suggestionCard
    if (card != null && cardText != null) {
        val tone = MaterialTheme.colorScheme.primary
        Surface(
            shape = RoundedCornerShape(8.dp),
            color = tone.copy(alpha = 0.08f),
            modifier = Modifier.fillMaxWidth().border(1.dp, tone.copy(alpha = 0.45f), RoundedCornerShape(8.dp)).testTag("flow-cal-suggestion"),
        ) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(cardText, style = MaterialTheme.typography.bodySmall)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    CremaButton(onClick = onTurnOn, variant = CremaButtonVariant.Outlined, enabled = !remote, label = "Turn on auto calibration")
                    CremaButton(onClick = { onNotNow(card.profileId) }, variant = CremaButtonVariant.Text, enabled = !remote, label = "Not now")
                }
            }
        }
    }
}

/**
 * [FlowCalShotLine] for one stored shot: its "Flow ×v" ([multiplier]) with
 * what the ledger says of it (read-only), linked to its profile's sheet, and
 * its suggestion card.
 */
@Composable
internal fun FlowCalShotLineFor(
    shotId: String,
    profileId: String?,
    multiplier: Float?,
    flow: FlowCalController.Ui,
    controller: FlowCalController,
    nameOf: (String) -> String,
    style: TextStyle,
    color: Color,
) {
    val base = coffee.crema.ui.flowMultiplierLine(multiplier) ?: return
    val view = flow.view
    val suffix = remember(shotId, profileId, view) { controller.shotLine(shotId, profileId) }
    val ready = view?.machine == FlowCalMachine.Ready
    FlowCalShotLine(
        base = base,
        suffix = suffix,
        profileId = profileId?.takeIf { ready },
        card = view?.profiles?.firstOrNull { it.cardShotId == shotId && it.copy?.suggestionCard != null },
        remote = view?.remote == true,
        onOpen = controller::open,
        onTurnOn = { controller.setSwitch(true) },
        onNotNow = controller::dismissSuggestion,
        style = style,
        color = color,
    )
}
