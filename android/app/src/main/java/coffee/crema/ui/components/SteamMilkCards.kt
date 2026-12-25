package coffee.crema.ui.components

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.core.MachineState
import coffee.crema.core.SteamMilkStatus
import coffee.crema.core.SteamRunView
import coffee.crema.core.SteamTopUp
import coffee.crema.ui.HeatingAmber
import coffee.crema.ui.MainUiState
import coffee.crema.ui.ProbePlan
import coffee.crema.ui.ProbeRun
import coffee.crema.ui.behind
import coffee.crema.ui.probe
import coffee.crema.ui.probePlan
import coffee.crema.ui.probeRun
import coffee.crema.ui.SteamDone
import coffee.crema.ui.SteamLine
import coffee.crema.ui.SteamMilkUi
import coffee.crema.ui.SteamNote
import coffee.crema.ui.SteamStepCard
import coffee.crema.ui.fmt
import coffee.crema.ui.line
import coffee.crema.ui.milkText
import coffee.crema.ui.steamDone
import coffee.crema.ui.steamJug
import coffee.crema.ui.steamLine
import coffee.crema.ui.steamNote
import coffee.crema.ui.steamSeconds
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import kotlinx.coroutines.delay

/*
 * Steam from milk weight on Brew and in Quick Controls (#848), as drawn in
 * planning/designs/steam/steam.html sections 1 to 5. [wide] is the tablet: a
 * card of the Brew column, where the phone has a strip over the ready card.
 */

/**
 * [SteamCardLine] for [ui]. A remote's hub does the calibrating, so it offers no
 * link. [time]: the stepper shows the steam time or Stop at, where a milk
 * probe's own line says what is set (#857).
 */
@Composable
fun SteamCardLine(ui: MainUiState, time: Boolean, onCalibrate: () -> Unit) = SteamCardLine(
    ui.steamMilk, jug = ui.steamJug(), unit = ui.weightUnit, steaming = ui.machineStateName == MachineState.Steam,
    onCalibrate = onCalibrate.takeIf { ui.mirror == null },
    problemsOnly = time && ui.probe != null,
)

/** The line under the Steam card's stepper, in every state (section 5). */
@Composable
fun SteamCardLine(steam: SteamMilkUi, jug: String?, unit: String, steaming: Boolean, onCalibrate: (() -> Unit)?, modifier: Modifier = Modifier, problemsOnly: Boolean = false) {
    val line = steamLine(steam, jug, unit, steaming, rememberMinuteClock(steam.appliedAtWallMs)) ?: return
    val status = steam.view?.status
    if (problemsOnly && (status == SteamMilkStatus.Set || status == SteamMilkStatus.NoMilk) && line.tone != SteamLine.Tone.Warn) return
    Row(modifier.testTag("steam-line"), verticalAlignment = Alignment.CenterVertically) {
        if (line.tone == SteamLine.Tone.Set) {
            PhIcon("check", sizeDp = 14, tint = CremaTheme.telemetry.success)
            Spacer(Modifier.width(6.dp))
        }
        val color = when (line.tone) {
            SteamLine.Tone.Quiet -> MaterialTheme.colorScheme.onSurfaceVariant
            SteamLine.Tone.Set -> MaterialTheme.colorScheme.onSurface
            SteamLine.Tone.Warn -> HeatingAmber
        }
        Text(line.text, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, color = color)
        if (line.calibrate && onCalibrate != null) CalibrateLink(color, onCalibrate)
    }
}

@Composable
private fun CalibrateLink(dotColor: Color, onCalibrate: () -> Unit) {
    Text(" · ", style = MaterialTheme.typography.bodySmall, color = dotColor)
    Text(
        "Calibrate",
        Modifier.clip(RoundedCornerShape(6.dp)).clickable(role = Role.Button, onClick = onCalibrate).padding(vertical = 4.dp),
        style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.SemiBold),
        color = MaterialTheme.colorScheme.primary,
    )
}

/** Wall-clock ms that moves each minute while [since] is set, for "12 min ago". */
@Composable
private fun rememberMinuteClock(since: Long?): Long {
    var now by remember(since) { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(since) {
        while (since != null) {
            delay(60_000)
            now = System.currentTimeMillis()
        }
    }
    return now
}

/** Brew shows a steam card now, at rest: after a steam, or after a milk weigh. */
fun MainUiState.hasSteamRestingCard(): Boolean = steamDone() != null || steamNote() != null

/** Brew at rest: the steam that just ended, else the last milk weigh's note. */
@Composable
fun SteamRestingCard(ui: MainUiState, wide: Boolean, onTopUp: () -> Unit, onCalibrate: () -> Unit, modifier: Modifier = Modifier) {
    val done = ui.steamDone()
    val note = ui.steamNote()
    if (done != null) SteamDoneCard(done, wide, ui.weightUnit, onTopUp, modifier)
    else if (note != null) SteamNoteCard(note, wide, ui.weightUnit, onCalibrate.takeIf { ui.mirror == null }, modifier, ui.probePlan())
}

/** The note on Brew: "Steam set · 34 s", or "Steam time not set" and why. With a milk probe in charge, "Steam stops at 60 °C". */
@Composable
fun SteamNoteCard(note: SteamNote, wide: Boolean, unit: String, onCalibrate: (() -> Unit)?, modifier: Modifier = Modifier, probe: ProbePlan? = null) {
    val set = note.notSet == null
    val plan = probe?.takeIf { set && note.neededS == null }
    val title = plan?.let { "Steam stops at ${it.stopsAt}" } ?: note.title
    val milk = note.milkG?.let { "${milkText(it, unit)} milk" }
    val icon: @Composable () -> Unit = {
        if (set) PhIcon("check", sizeDp = 16, tint = CremaTheme.telemetry.success) else PhIcon("warning", sizeDp = 16, tint = HeatingAmber)
    }
    val reason: @Composable () -> Unit = {
        note.reason(unit)?.let { why ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(why, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (note.calibrate && onCalibrate != null) CalibrateLink(MaterialTheme.colorScheme.onSurfaceVariant, onCalibrate)
            }
        }
    }
    val spoken = modifier.semantics { liveRegion = LiveRegionMode.Polite }.testTag("steam-note")
    if (wide) SteamCard(spoken, alpha = plan != null) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            icon()
            SteamTitle(title, wide = true)
        }
        if (plan != null) {
            SteamSub(listOfNotNull("Milk ${plan.milk}", milk).joinToString(" · "))
            SteamSub(plan.backstop.replaceFirstChar(Char::uppercase))
        } else if (set && milk != null) SteamSub(listOfNotNull(milk, note.jug?.let { "in $it" }).joinToString(" "))
        reason()
    } else SteamStrip(spoken) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            icon()
            SteamTitle(title, wide = false, Modifier.weight(1f))
            if (plan != null) MonoMeta("milk ${plan.milk}") else milk?.let { MonoMeta(it) }
        }
        if (plan != null) AlphaSub(listOfNotNull(milk, plan.backstop).joinToString(" · "))
        reason()
    }
}

/** [SteamRunCard] on this device's Brew: a remote has Stop, without −5 s. */
@Composable
fun SteamRunCard(ui: MainUiState, run: SteamRunView, elapsedMs: Long, wide: Boolean, onStopSooner: () -> Unit, onStop: () -> Unit) =
    SteamRunCard(run, elapsedMs, wide, ui.weightUnit, onStopSooner.takeIf { ui.mirror == null }, onStop, probe = ui.probeRun())

/**
 * Steaming: the time against when it stops, and −5 s and Stop; once the timer
 * ends, "Lift the jug away" and Purge. At a group head Crema has no button.
 *
 * With a milk probe in charge (#857) the temperature leads and the seconds go
 * underneath; a problem with the probe gives the card back to the timer.
 */
@Composable
fun SteamRunCard(
    run: SteamRunView,
    elapsedMs: Long,
    wide: Boolean,
    unit: String,
    /** Null on a remote: the hub alone asks for an earlier stop. */
    onStopSooner: (() -> Unit)?,
    onStop: () -> Unit,
    modifier: Modifier = Modifier,
    /** Inside a recipe's step card (#856), which draws the surface: no card of its own. */
    bare: Boolean = false,
    probe: ProbeRun? = null,
) {
    val color = CremaTheme.telemetry.modeSteam
    val lead = probe?.takeIf { it.leads && !run.puffing }
    val elapsedS = elapsedMs / 1000f
    val stopsAtS = run.stopsAtS
    val fraction = lead?.fraction ?: if (stopsAtS != null && stopsAtS > 0f) (elapsedS / stopsAtS).coerceIn(0f, 1f) else 0f
    val counter = if (stopsAtS == null) fmt("%.1f", elapsedS) else fmt("%.1f / %.0f", elapsedS, stopsAtS)
    val tagged = modifier.testTag("steam-run")
    val puffLine = if (run.appStop) "The wand puffs until you purge it." else "The wand puffs until you purge it at the group head."
    val lines: @Composable () -> Unit = {
        if (lead != null) ProbeLines(run, lead, run.milkG?.takeIf { wide && !bare }?.let { "${milkText(it, unit)} milk" }, elapsedS, alpha = !wide || bare)
        else {
            val note = probe?.note
            if (note != null) SteamSub(note, HeatingAmber) else SteamSub(run.line(unit))
            if (!run.appStop) SteamSub("Stop at the group head.")
        }
    }
    if (wide || bare) SteamCard(tagged, eyebrow = "Mode", bare, alpha = probe != null) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                PhIcon("cloud", sizeDp = 16, tint = color)
                if (lead?.stopNow == true) StopNow()
                else Text("Steam", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (lead != null) ProbeReading(lead)
            else CremaValueUnit(counter, "s", valueSize = 15.sp, unitSize = 10.sp, valueColor = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        SteamBar(fraction, color)
        if (run.puffing) {
            SteamTitle("Lift the jug away", wide = true)
            SteamSub(puffLine)
        } else lines()
        if (run.appStop) Row(Modifier.fillMaxWidth().padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (run.puffing) CremaButton(onStop, Modifier.weight(1f), CremaButtonVariant.Tonal, label = "Purge")
            else {
                if (onStopSooner != null) CremaButton(onStopSooner, Modifier.weight(1f), CremaButtonVariant.Outlined, enabled = run.canStopSooner, label = "−5 s")
                CremaButton(onStop, Modifier.weight(1f), CremaButtonVariant.Tonal, label = "Stop")
            }
        }
    } else SteamStrip(tagged, tint = color) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Box(Modifier.width(8.dp).height(8.dp).clip(RoundedCornerShape(4.dp)).background(color))
            if (lead?.stopNow == true) StopNow(Modifier.weight(1f))
            else SteamTitle(if (run.puffing) "Lift the jug away" else "Steaming", wide = false, Modifier.weight(1f))
            MonoMeta(if (lead != null) lead.reading + (if (lead.stopNow) "" else " → ${lead.to}") else if (run.puffing) steamSeconds(stopsAtS ?: elapsedS) else "$counter s", MaterialTheme.colorScheme.onSurface)
            if (run.appStop) {
                if (run.puffing) StripPill("Purge", onStop)
                else {
                    if (onStopSooner != null) StripPill("−5 s", onStopSooner, enabled = run.canStopSooner)
                    StripPill("Stop", onStop)
                }
            }
        }
        SteamBar(fraction, color)
        if (run.puffing) SteamSub(puffLine) else lines()
    }
}

/** "42 °C → 60 °C", in place of the seconds. */
@Composable
private fun ProbeReading(probe: ProbeRun) = Row(verticalAlignment = Alignment.CenterVertically) {
    val style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum")
    Text(probe.reading, style = style.copy(fontSize = 20.sp), color = MaterialTheme.colorScheme.onSurface, maxLines = 1)
    if (!probe.stopNow) Text(" → ${probe.to}", style = style.copy(fontSize = 13.sp), color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
}

/** The cue where Crema can't stop the machine itself; spoken as it appears. */
@Composable
private fun StopNow(modifier: Modifier = Modifier) = Text(
    "Stop now", modifier.semantics { liveRegion = LiveRegionMode.Assertive },
    style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.SemiBold), color = HeatingAmber,
)

/** Under the bar while the probe leads. */
@Composable
private fun ProbeLines(run: SteamRunView, probe: ProbeRun, milk: String?, elapsedS: Float, alpha: Boolean) {
    if (probe.stopNow) {
        val timer = "If you don’t, the timer stops it${run.stopsAtS?.let { " at ${steamSeconds(it)}" }.orEmpty()}."
        SteamSub("${if (run.appStop) "Tap Stop." else "Stop at the group head."} $timer", MaterialTheme.colorScheme.onSurface)
        return
    }
    if (!probe.warn) probe.behind(milk, elapsedS, run.stopsAtS, run.appStop).let { if (alpha) AlphaSub(it) else SteamSub(it) }
    probe.sooner?.let { SteamSub(it) }
    probe.note?.let { SteamSub(it, if (probe.warn) HeatingAmber else MaterialTheme.colorScheme.onSurfaceVariant) }
    if (!run.appStop) SteamSub(
        if (probe.firmware) "The Bengle stops itself. To stop sooner, use the group head." else "Crema says when. You stop it at the group head.",
        MaterialTheme.colorScheme.onSurface,
    )
}

/** After steaming, for a minute: what was steamed, the wand, and Top up 5 s. */
@Composable
fun SteamDoneCard(done: SteamDone, wide: Boolean, unit: String, onTopUp: () -> Unit, modifier: Modifier = Modifier) {
    val tagged = modifier.semantics { liveRegion = LiveRegionMode.Polite }.testTag("steam-done")
    val milk = done.milkG?.let { "${milkText(it, unit)} milk" }
    val probe = done.probe
    val probeSub = probe?.let { it.sub ?: listOfNotNull("${steamSeconds(done.steamedS)} of steam", milk).joinToString(" · ") }
    val wipe = "Wipe the wand. The DE1 purged it."
    val again = "Wand back in the milk · press Steam"
    val topUp = done.topUp
    if (wide) SteamCard(tagged) {
        if (topUp == SteamTopUp.Set) {
            SteamTitle("Set to 5 s", wide = true)
            SteamSub(again)
        } else {
            SteamTitle(done.title, wide = true)
            (probeSub ?: milk)?.let { SteamSub(it) }
            Text(wipe, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface)
            CremaButton(onTopUp, Modifier.fillMaxWidth().padding(top = 4.dp), CremaButtonVariant.Outlined, enabled = topUp == SteamTopUp.Offered, label = "Top up 5 s")
        }
    } else SteamStrip(tagged) {
        if (topUp == SteamTopUp.Set) {
            SteamTitle("Set to 5 s", wide = false)
            MonoMeta(again)
        } else {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SteamTitle(done.title, wide = false, Modifier.weight(1f))
                milk?.takeIf { probe == null }?.let { MonoMeta(it) }
                StripPill("Top up 5 s", onTopUp, enabled = topUp == SteamTopUp.Offered)
            }
            probe?.sub?.let { SteamSub(it) }
            Text(wipe, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface)
        }
    }
}

/**
 * A recipe's Steam step on the runner's step card, before it steams (#856,
 * design sections 6, 7 and 11): the milk to pour, the time set for it, or why
 * none is, then the wand. [poured] is how much of the recipe's milk is in the
 * jug, 0 to 1. Start steam, or the group head, starts it. [probe] is the milk
 * probe that stops it (#857); the core leaves it out of a step for a time.
 */
@Composable
fun SteamStepBody(card: SteamStepCard, poured: Float, groupHead: Boolean, onCalibrate: (() -> Unit)?, modifier: Modifier = Modifier, probe: ProbePlan? = null) {
    val plan = probe?.takeIf { card.kind != SteamStepCard.Kind.Weigh }
    val set = card.kind != SteamStepCard.Kind.NotSet
    Column(modifier.fillMaxWidth().testTag("steam-step"), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            when (card.kind) {
                SteamStepCard.Kind.Set -> PhIcon("check", sizeDp = 16, tint = CremaTheme.telemetry.success)
                SteamStepCard.Kind.NotSet -> PhIcon("warning", sizeDp = 16, tint = HeatingAmber)
                else -> Unit
            }
            SteamTitle(plan?.takeIf { set }?.let { "Steam stops at ${it.stopsAt}" } ?: card.title, wide = true)
        }
        if (card.kind == SteamStepCard.Kind.Weigh) SteamBar(
            poured.coerceIn(0f, 1f), CremaTheme.telemetry.weight,
            Modifier.semantics { contentDescription = "Milk in the jug"; progressBarRangeInfo = ProgressBarRangeInfo(poured.coerceIn(0f, 1f), 0f..1f) },
        )
        card.sub?.let {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(it, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (card.calibrate && onCalibrate != null) CalibrateLink(MaterialTheme.colorScheme.onSurfaceVariant, onCalibrate)
            }
        }
        plan?.let { AlphaSub("Milk ${it.milk} · ${if (set) it.backstop else "the probe stops it at ${it.stopsAt}"}") }
        if (card.ready) Text(
            if (groupHead) "Press Steam on the group head." else "Wand in the milk, then start steam.",
            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface,
        )
    }
}

/**
 * The minute after a recipe steamed (#856, design sections 9 to 11), on the
 * Done card or under the next step: what was steamed, the wand, and Top up
 * 5 s. Once the DE1 holds the 5 s, Start steam is here: the big button is the
 * recipe's. Only for a DE1 at rest: both would end whatever it is doing.
 */
@Composable
fun SteamAfter(done: SteamDone, onTopUp: () -> Unit, onStart: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }.testTag("steam-after"),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (done.topUp == SteamTopUp.Set) {
            SteamTitle("Set to 5 s", wide = true)
            SteamSub("Wand back in the milk.")
            CremaButton(onStart, variant = CremaButtonVariant.Tonal, label = "Start steam")
        } else {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SteamTitle(done.title, wide = false, Modifier.weight(1f))
                StripPill("Top up 5 s", onTopUp, enabled = done.topUp == SteamTopUp.Offered)
            }
            done.probe?.sub?.let { SteamSub(it) }
            Text("Wipe the wand. The DE1 purged it.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface)
        }
    }
}

@Composable
private fun SteamTitle(text: String, wide: Boolean, modifier: Modifier = Modifier) = Text(
    text, modifier,
    style = if (wide) MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.Medium) else MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold),
    color = MaterialTheme.colorScheme.onSurface,
)

@Composable
private fun SteamSub(text: String, color: Color = MaterialTheme.colorScheme.onSurfaceVariant, modifier: Modifier = Modifier) =
    Text(text, modifier, style = MaterialTheme.typography.bodySmall, color = color)

/** [SteamSub] with the Alpha tag, where the card has no head to carry it. */
@Composable
private fun AlphaSub(text: String) = Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
    SteamSub(text, modifier = Modifier.weight(1f, fill = false))
    AlphaPill()
}

@Composable
private fun MonoMeta(text: String, color: Color = MaterialTheme.colorScheme.onSurfaceVariant) = Text(
    text,
    style = TextStyle(fontFamily = JetBrainsMono, fontSize = 13.sp, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum"),
    color = color,
    maxLines = 1,
)

/** The tablet's card in the Brew column. */
@Composable
private fun SteamCard(modifier: Modifier, eyebrow: String = "Steam", bare: Boolean = false, alpha: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
    if (bare) {
        Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(5.dp), content = content)
        return
    }
    CremaCard(modifier.fillMaxWidth()) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Eyebrow(eyebrow)
                if (alpha) AlphaPill()
            }
            content()
        }
    }
}

/** The phone's strip over the ready card. [tint] washes it while steaming. */
@Composable
private fun SteamStrip(modifier: Modifier, tint: Color? = null, content: @Composable ColumnScope.() -> Unit) {
    val base = MaterialTheme.colorScheme.surfaceContainer
    Surface(
        modifier.fillMaxWidth(),
        shape = RoundedCornerShape(14.dp),
        color = tint?.let { androidx.compose.ui.graphics.lerp(base, it, 0.16f) } ?: base,
    ) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(8.dp), content = content)
    }
}

/** A small pill on the phone's strip, with a 40 dp touch target. */
@Composable
private fun StripPill(label: String, onClick: () -> Unit, enabled: Boolean = true) {
    androidx.compose.material3.FilledTonalButton(
        onClick, Modifier.height(40.dp), enabled = enabled, contentPadding = PaddingValues(horizontal = 14.dp),
        colors = androidx.compose.material3.ButtonDefaults.filledTonalButtonColors(
            containerColor = MaterialTheme.colorScheme.surfaceContainerHighest, contentColor = MaterialTheme.colorScheme.onSurface,
        ),
    ) { Text(label, style = MaterialTheme.typography.labelMedium, maxLines = 1) }
}

@Composable
private fun SteamBar(fraction: Float, color: Color, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(999.dp)).background(MaterialTheme.colorScheme.surfaceContainerHighest)) {
        Box(Modifier.fillMaxWidth(fraction).fillMaxHeight().clip(RoundedCornerShape(999.dp)).background(color))
    }
}
