package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.unit.dp
import coffee.crema.ui.fmt
import coffee.crema.ui.idleSleepChoices
import coffee.crema.ui.idleSleepIndex
import coffee.crema.ui.idleSleepLabel
import kotlin.math.roundToInt

/** "Sleep after" — the hint under the idle-sleep stepper. */
const val IDLE_SLEEP_HINT =
    "Put the DE1 to sleep after this long unused, however it woke: from Crema, its own button or a scheduled wake. Touches in Crema, brewing, steaming and rinsing count as use; scale readings don't."

/** The screensaver row's hint — screen only since the idle timer owns sleep. */
const val SCREENSAVER_HINT = "Show the selected screensaver after this long idle. Screen only — the machine sleeps on its own timer (Machine → Sleep after)."

/** The wake-with-saver row's hint (de1app: tapping the saver wakes the machine). */
const val WAKE_WITH_SAVER_HINT =
    "Tapping the screensaver while the DE1 sleeps also wakes it, and it starts heating. Off: the tap only dismisses — wake with the power button."

/**
 * The "Sleep after" row (Settings → Machine → Machine sleep), shared by the
 * tablet and phone settings: a stepper over the core's idle-sleep choices
 * (Never / 15 / 30 / 60 / 90 / 120 min), de1app's "Cool down after" and
 * Decenza's auto-sleep, default 30.
 */
@Composable
fun IdleSleepRow(minutes: Int, onChange: (Int) -> Unit, style: CremaStepperStyle, gate: RowGate = RowGate.Open) {
    val choices = remember { idleSleepChoices() }
    CremaSettingsRow("Sleep after", IDLE_SLEEP_HINT, gate = gate) {
        CremaStepper(
            value = idleSleepIndex(minutes, choices).toDouble(),
            step = 1.0,
            min = 0.0,
            max = (choices.size - 1).toDouble(),
            fmt = { idleSleepLabel(choices[it.toInt().coerceIn(0, choices.size - 1)]) },
            style = style,
            onChange = { onChange(choices[it.toInt().coerceIn(0, choices.size - 1)]) },
        )
    }
}

/** The schedule rows' note: when it works, said plainly. */
const val SCHEDULE_HINT =
    "Works while Crema is open, or kept connected in the background while plugged in. A wake never changes the selected profile."

/** ISO weekdays, Monday first. */
private val SCHEDULE_DAYS = listOf("M", "T", "W", "T", "F", "S", "S")

/** Whether toggling [iso] is allowed: never the last day left, which would
 *  turn the entry into every day. */
internal fun canToggleScheduleDay(days: List<UByte>?, iso: Int): Boolean =
    !(days != null && days.size == 1 && days[0].toInt() == iso)

/** Every day reads as an empty list (the core's "every day"); the last day
 *  left stays. */
internal fun toggleScheduleDay(days: List<UByte>?, iso: Int): List<UByte> {
    if (!canToggleScheduleDay(days, iso)) return days.orEmpty()
    val all = if (days.isNullOrEmpty()) (1..7).toList() else days.map { it.toInt() }
    val next = if (iso in all) all - iso else (all + iso).sorted()
    return if (next.size == 7) emptyList() else next.map { it.toUByte() }
}

private fun dayOn(days: List<UByte>?, iso: Int) = days.isNullOrEmpty() || days.any { it.toInt() == iso }

@Composable
private fun ScheduleDayChips(days: List<UByte>?, onChange: (List<UByte>) -> Unit) {
    androidx.compose.foundation.layout.Row(horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(2.dp)) {
        SCHEDULE_DAYS.forEachIndexed { i, label ->
            val iso = i + 1
            androidx.compose.material3.FilterChip(
                selected = dayOn(days, iso),
                enabled = canToggleScheduleDay(days, iso),
                onClick = { onChange(toggleScheduleDay(days, iso)) },
                label = { androidx.compose.material3.Text(label) },
            )
        }
    }
}

/**
 * The scheduled wake / sleep rows (Settings → Machine → Machine sleep), shared
 * by the tablet and phone settings: the switch, and each wake and sleep time
 * with its days. After a wake, "Sleep after" sleeps the machine (X36).
 */
@Composable
fun MachineScheduleRows(
    schedule: coffee.crema.core.MachineSchedule?,
    isBengle: Boolean,
    onChange: (coffee.crema.core.MachineSchedule) -> Unit,
    /** From `MainUiState.gate(Setting.MACHINE_SCHEDULE)`. The schedule is
     *  read-only on a remote: only the device holding the DE1 arms one, so a
     *  row that doesn't take edits collapses to one line. */
    gate: RowGate = RowGate.Open,
    /** The hub's name, on a paired remote. */
    hubLabel: String = "the machine's device",
) {
    if (!gate.editable) {
        // A remote shows the hub's schedule read-only (#678 item 5); it never
        // arms one of its own. A hub before #678 sends none: unknown, not Off.
        CremaSettingsRow("Wake and sleep on a schedule", remoteScheduleLine(schedule, gate.unknown, hubLabel)) {}
        return
    }
    val s = schedule ?: coffee.crema.core.MachineSchedule(enabled = false)
    val wakes = s.wakes.orEmpty()
    val sleeps = s.sleeps.orEmpty()
    val hint = SCHEDULE_HINT +
        if (isBengle) {
            " This Bengle also keeps the wake times itself, so it wakes with Crema closed, and stays awake for its window."
        } else {
            " After a wake, the machine sleeps by Sleep after."
        }
    CremaSettingsRow("Wake and sleep on a schedule", hint, gate = gate) {
        CremaSwitch(s.enabled, { onChange(s.copy(enabled = it)) })
    }
    wakes.forEachIndexed { i, w ->
        fun set(next: coffee.crema.core.WakeTime) = onChange(s.copy(wakes = wakes.mapIndexed { j, x -> if (j == i) next else x }))
        CremaSettingsRow("Wake at ${fmt("%02d:%02d", w.hour.toInt(), w.minute.toInt())}", stacked = true, gate = gate) {
            androidx.compose.foundation.layout.FlowRow(
                horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(8.dp),
                verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(6.dp),
            ) {
                CremaStepper(value = w.hour.toDouble(), unit = "h", step = 1.0, min = 0.0, max = 23.0, fmt = { fmt("%02.0f", it) }, style = CremaStepperStyle.BareCompact, onChange = { set(w.copy(hour = it.toInt().toUByte())) })
                CremaStepper(value = w.minute.toDouble(), unit = "min", step = 5.0, min = 0.0, max = 55.0, fmt = { fmt("%02.0f", it) }, style = CremaStepperStyle.BareCompact, onChange = { set(w.copy(minute = it.toInt().toUByte())) })
                ScheduleDayChips(w.days) { set(w.copy(days = it)) }
                if (isBengle) {
                    // The Bengle's own firmware window, ending sooner at the
                    // next sleep: its keep-awake (X18). A classic DE1's wake
                    // has none: "Sleep after" sleeps it (X36).
                    androidx.compose.material3.Text("Bengle awake", style = androidx.compose.material3.MaterialTheme.typography.labelMedium)
                    CremaSegmentedButton(
                        options = listOf(SegOption("", "4 h"), SegOption("30", "30 min"), SegOption("60", "1 h"), SegOption("120", "2 h")),
                        value = w.keepAwakeMin?.toString() ?: "",
                        onChange = { set(w.copy(keepAwakeMin = it.toUIntOrNull())) },
                        compact = true,
                    )
                }
                CremaSwitch(w.enabled, { set(w.copy(enabled = it)) })
                CremaButton(onClick = { onChange(s.copy(wakes = wakes.filterIndexed { j, _ -> j != i })) }, variant = CremaButtonVariant.Text, danger = true, label = "Remove")
            }
        }
    }
    // #678: the firmware entries past what a Bengle holds, from the core;
    // the push still sends the first ones, and saving is never blocked.
    if (isBengle && s.enabled) {
        val plan = androidx.compose.runtime.remember(s) { firmwareWakeWindowPlan(s) }
        if (plan != null && plan.dropped > 0u) {
            CremaSettingsRow(
                "Your Bengle can hold ${plan.cap} wake times. The last ${plan.dropped} won't wake it.",
                gate = gate,
            ) {}
        }
    }
    sleeps.forEachIndexed { i, t ->
        fun set(next: coffee.crema.core.SleepTime) = onChange(s.copy(sleeps = sleeps.mapIndexed { j, x -> if (j == i) next else x }))
        CremaSettingsRow("Sleep at ${fmt("%02d:%02d", t.hour.toInt(), t.minute.toInt())}", stacked = true, gate = gate) {
            androidx.compose.foundation.layout.FlowRow(
                horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(8.dp),
                verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(6.dp),
            ) {
                CremaStepper(value = t.hour.toDouble(), unit = "h", step = 1.0, min = 0.0, max = 23.0, fmt = { fmt("%02.0f", it) }, style = CremaStepperStyle.BareCompact, onChange = { set(t.copy(hour = it.toInt().toUByte())) })
                CremaStepper(value = t.minute.toDouble(), unit = "min", step = 5.0, min = 0.0, max = 55.0, fmt = { fmt("%02.0f", it) }, style = CremaStepperStyle.BareCompact, onChange = { set(t.copy(minute = it.toInt().toUByte())) })
                ScheduleDayChips(t.days) { set(t.copy(days = it)) }
                CremaSwitch(t.enabled, { set(t.copy(enabled = it)) })
                CremaButton(onClick = { onChange(s.copy(sleeps = sleeps.filterIndexed { j, _ -> j != i })) }, variant = CremaButtonVariant.Text, danger = true, label = "Remove")
            }
        }
    }
    CremaSettingsRow("Add a time", gate = gate) {
        androidx.compose.foundation.layout.Row(horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(4.dp)) {
            CremaButton(onClick = { onChange(s.copy(wakes = wakes + coffee.crema.core.WakeTime(hour = 7u.toUByte(), minute = 0u.toUByte(), enabled = true))) }, variant = CremaButtonVariant.Text, label = "Wake")
            CremaButton(onClick = { onChange(s.copy(sleeps = sleeps + coffee.crema.core.SleepTime(hour = 22u.toUByte(), minute = 0u.toUByte(), enabled = true))) }, variant = CremaButtonVariant.Text, label = "Sleep")
        }
    }
}

/** The read-only line a paired remote shows for the hub's schedule (#678). */
internal fun remoteScheduleLine(schedule: coffee.crema.core.MachineSchedule?, unknown: Boolean, hub: String): String {
    if (unknown || schedule == null) return "Set on $hub"
    if (!schedule.enabled) return "Off \u00b7 set on $hub"
    val names = listOf("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
    fun days(d: List<UByte>?): String =
        if (d.isNullOrEmpty() || d.size == 7) "every day" else d.sortedBy { it }.joinToString(", ") { names[(it.toInt() - 1).coerceIn(0, 6)] }
    val wakes = schedule.wakes.orEmpty().filter { it.enabled }
        .map { "wake ${fmt("%02d:%02d", it.hour.toInt(), it.minute.toInt())} ${days(it.days)}" }
    val sleeps = schedule.sleeps.orEmpty().filter { it.enabled }
        .map { "sleep ${fmt("%02d:%02d", it.hour.toInt(), it.minute.toInt())} ${days(it.days)}" }
    val parts = (wakes + sleeps).ifEmpty { listOf("on, no times") }
    return parts.joinToString(" \u00b7 ").replaceFirstChar(Char::uppercase) + " \u00b7 set on $hub"
}

private val planJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true; encodeDefaults = false; explicitNulls = false }

/** The core's `firmware_wake_window_plan` for [schedule] (#678), or null. */
internal fun firmwareWakeWindowPlan(
    schedule: coffee.crema.core.MachineSchedule,
    core: (String) -> String = { coffee.crema.core.firmwareWakeWindowPlanJson(it) },
): coffee.crema.core.FirmwareWakeWindowPlan? = runCatching {
    planJson.decodeFromString(
        coffee.crema.core.FirmwareWakeWindowPlan.serializer(),
        core(planJson.encodeToString(coffee.crema.core.MachineSchedule.serializer(), schedule)),
    )
}.getOrNull()

/** Both phone and tablet use the same modes and editable idle minutes. */
@Composable
fun DisplayIdleRows(
    saverMin: Int, onSaver: (Int) -> Unit,
    screenOffMin: Int?, onScreenOff: (Int?) -> Unit,
    style: CremaStepperStyle,
) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val stacked = LocalSettingsRowDense.current || maxWidth < 600.dp
        Column {
            CremaSettingsRow(
                "Screensaver after",
                "$SCREENSAVER_HINT Both display deadlines count from the same last activity; the screen may turn off before the saver.",
                stacked = stacked,
            ) {
                IdleControls(stacked) {
                    CremaSegmentedButton(
                        options = listOf(SegOption("never", "Never"), SegOption("after", "After")),
                        value = if (saverMin == 0) "never" else "after",
                        onChange = { onSaver(if (it == "never") 0 else saverMin.takeIf { n -> n > 0 } ?: 30) },
                        uniform = true,
                        fillWidth = stacked,
                    )
                    if (saverMin > 0) IdleMinutes(saverMin, onSaver, style)
                }
            }
            CremaSettingsRow(
                "Screen off after",
                "System default follows the device timeout. Never holds while Crema is visible. After releases the hold once that many idle minutes have passed; the device turns the screen off. Brewing and required recipe or firmware holds still apply.",
                stacked = stacked,
            ) {
                IdleControls(stacked) {
                    val selected = when (screenOffMin) { null -> "System default"; 0 -> "Never"; else -> "After" }
                    var open by remember { mutableStateOf(false) }
                    Box {
                        CremaSettingsSelect(selected, onClick = { open = true })
                        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                            listOf("System default", "Never", "After").forEach { mode ->
                                DropdownMenuItem(text = { Text(mode) }, onClick = {
                                    open = false
                                    onScreenOff(when (mode) {
                                        "System default" -> null
                                        "Never" -> 0
                                        else -> screenOffMin?.takeIf { it > 0 } ?: 30
                                    })
                                })
                            }
                        }
                    }
                    if (screenOffMin != null && screenOffMin > 0) IdleMinutes(screenOffMin, onScreenOff, style)
                }
            }
        }
    }
}

@Composable
private fun IdleControls(stacked: Boolean, content: @Composable () -> Unit) {
    if (stacked) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { content() }
    } else {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) { content() }
    }
}

@Composable
private fun IdleMinutes(minutes: Int, onChange: (Int) -> Unit, style: CremaStepperStyle) {
    CremaStepper(
        value = minutes.toDouble(), unit = "min", step = 1.0,
        min = 1.0, max = Int.MAX_VALUE.toDouble(), fmt = { fmt("%.0f", it) },
        style = style, onChange = { onChange(it.roundToInt()) },
    )
}
