package coffee.crema.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.core.VesselReadout
import coffee.crema.settings.Setting
import coffee.crema.ui.gate
import coffee.crema.ui.LiveReadouts
import coffee.crema.ui.TARE_THEN_WEIGH
import coffee.crema.ui.cupScaleBusy
import coffee.crema.ui.doseReadingG
import coffee.crema.ui.picksVessels
import coffee.crema.ui.vesselsHere
import coffee.crema.ui.rememberVessel
import coffee.crema.ui.scaleAssignmentBusy
import kotlinx.coroutines.delay
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.RowLinkAction
import coffee.crema.ui.RowStatus
import coffee.crema.ui.ScaleLink
import coffee.crema.ui.ScaleRowRole
import coffee.crema.ui.assignedScaleRoles
import coffee.crema.ui.brewRowStatus
import coffee.crema.ui.convertWeight
import coffee.crema.ui.doseRowStatus
import coffee.crema.ui.formatWeight
import coffee.crema.ui.rowGrams
import coffee.crema.ui.rowLinkAction
import coffee.crema.ui.rowMeta
import coffee.crema.ui.activeProfile
import coffee.crema.ui.awaitingHubValues
import coffee.crema.ui.effectiveBrew
import coffee.crema.ui.scaleAssigned
import coffee.crema.ui.scaleAssignmentIdle
import coffee.crema.ui.timerClock
import coffee.crema.ui.scaleLink
import coffee.crema.ui.scaleRoleView
import coffee.crema.ui.screens.DoseScaleButtonsRows
import coffee.crema.ui.screens.ScaleButtonsSection
import coffee.crema.ui.screens.ScaleCapabilityRows
import coffee.crema.ui.screens.hasScaleCapabilityRows
import coffee.crema.ui.screens.showScaleButtonsSection
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll

/*
 * Devices › Scale, direction C "readouts in the table" (#988,
 * scale-page-redesign.md; owner decision 2026-12-11). Shared by the phone
 * (PhoneScaleScreen) and the tablet (ScaleScreen), as on web (#1058):
 *
 *  - No scale: one card that says what each role does, with Connect.
 *  - One table, one row per assigned scale, Dose before Brew. Each row is the
 *    instrument: role, model, battery, the cog, the live weight, one status
 *    line and Tare. One scale: its row is the hero (full width, large digits).
 *    Two: stacked on the phone, side by side on the tablet.
 *  - The one Connect button opens the Scales sheet ([ScalesSheetPanel]),
 *    where Pair expands the row into the chooser.
 *  - The cog opens that scale's settings ([ScaleSettingsBody]): a bottom
 *    sheet on the phone, the right column on the tablet.
 *
 * Tare and timer start are sent exactly as before (vm.tareScale,
 * vm.tareDoseScale, vm.startScaleTimer). Timer stop and reset
 * (vm.stopScaleTimer / vm.resetScaleTimer) are the core's own per-scale
 * frames, as web sends them.
 */

/** What the page needs from the live telemetry, read once per frame. */
internal data class ScaleLiveValues(
    val brewG: Float?,
    val doseG: Float?,
    val flowGs: Float?,
    val timerMs: Long?,
    /** The vessel on each scale (#670), or null. */
    val brewVessel: VesselReadout? = null,
    val doseVessel: VesselReadout? = null,
)

/** What a row's vessel does (#670): the chip, the ledger line and the weight's long press. */
internal data class RowVesselActions(
    /** Null on a remote, as [onPick]. */
    val onChip: ((ScaleRowRole, VesselReadout?) -> Unit)? = null,
    val onLedger: (ScaleRowRole) -> Unit = {},
    /** Null on a remote: the vessels are the hub's. */
    val onPick: ((ScaleRowRole) -> Unit)? = null,
    /** A tap on the weight: a tare, but for the brew scale not while a shot or hot water runs. */
    val onTapWeight: (ScaleRowRole) -> Unit = {},
)

/** The brew scale's own timer on its row (web's `timer` prop): the clock,
 *  whether we asked it to run (the scale doesn't echo that), toggle, reset. */
internal data class RowTimer(
    val label: String,
    val running: Boolean,
    val onToggle: () -> Unit,
    val onReset: () -> Unit,
)

/** The scale tab's body: the brew-away notice, then the empty card or the table. */
@Composable
internal fun ScalesTab(
    vm: MainViewModel,
    ui: MainUiState,
    live: ScaleLiveValues,
    wide: Boolean,
    /** The role whose settings are open beside the table (tablet), or null. */
    selected: ScaleRowRole?,
    pulse: ScaleRowRole?,
    onTare: (ScaleRowRole) -> Unit,
    onSettings: (ScaleRowRole) -> Unit,
    onOpenScales: () -> Unit,
    onConnect: (String) -> Unit,
    modifier: Modifier = Modifier,
    vesselActions: RowVesselActions = RowVesselActions(),
) {
    val roles = ui.assignedScaleRoles()
    // Held here, not in a row, so it survives the brew row moving when a
    // dose scale joins. Local, as on web: the scale doesn't echo it.
    var timerRunning by rememberSaveable { mutableStateOf(false) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        if (roles.isEmpty()) {
            ScalesEmptyCard(onOpenScales)
            return@Column
        }
        val brew = ui.scaleLink(ScaleRowRole.BREW)
        if (ScaleRowRole.BREW in roles && (brew == ScaleLink.RECONNECTING || brew == ScaleLink.DISCONNECTED)) {
            BrewAwayNotice(reconnecting = brew == ScaleLink.RECONNECTING)
        }
        CremaCard(Modifier.fillMaxWidth(), shape = RoundedCornerShape(20.dp)) {
            Row(
                Modifier.fillMaxWidth().padding(start = 18.dp, end = 12.dp, top = 10.dp, bottom = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Scales", style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold), modifier = Modifier.weight(1f))
                CremaButton(onClick = onOpenScales, variant = CremaButtonVariant.Tonal, icon = "plus", label = "Connect")
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            val row: @Composable (ScaleRowRole, Modifier) -> Unit = { role, m ->
                ScaleRowFor(
                    vm = vm,
                    ui = ui,
                    role = role,
                    live = live,
                    hero = roles.size == 1,
                    wide = wide,
                    selected = selected == role,
                    pulse = pulse == role,
                    timerRunning = timerRunning,
                    onTimerRunning = { timerRunning = it },
                    onTare = { onTare(role) },
                    onSettings = { onSettings(role) },
                    onConnect = onConnect,
                    vesselActions = vesselActions,
                    modifier = m,
                )
            }
            if (roles.size == 2 && wide) {
                Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
                    row(roles[0], Modifier.weight(1f).fillMaxHeight())
                    VerticalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    row(roles[1], Modifier.weight(1f).fillMaxHeight())
                }
            } else {
                roles.forEachIndexed { i, role ->
                    if (i > 0) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    row(role, Modifier.fillMaxWidth())
                }
            }
        }
    }
}

/** No scale yet: what each role does, and Connect. */
@Composable
internal fun ScalesEmptyCard(onConnect: () -> Unit) {
    // A short card, not a full-width band, on the tablet (web caps it the same).
    CremaCard(Modifier.widthIn(max = 640.dp).fillMaxWidth(), shape = RoundedCornerShape(20.dp)) {
        Column(Modifier.padding(horizontal = 22.dp, vertical = 22.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("No scales connected", style = MaterialTheme.typography.headlineSmall)
            Text(
                "Crema works with one scale or two. Connect whichever you use.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((role, job) in listOf(
                    ScaleRowRole.BREW to ScaleRowRole.BREW.job,
                    ScaleRowRole.DOSE to "${ScaleRowRole.DOSE.job} Never touches the shot.",
                )) {
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text(role.label, style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.SemiBold), modifier = Modifier.width(84.dp))
                        Text(job, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                    }
                }
            }
            Spacer(Modifier.height(2.dp))
            CremaButton(onClick = onConnect, variant = CremaButtonVariant.Filled, icon = "bluetooth", label = "Connect", modifier = Modifier.height(48.dp))
        }
    }
}

/** The brew scale is away: shots fall back to volume and time. */
@Composable
internal fun BrewAwayNotice(reconnecting: Boolean) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = warningAmber.copy(alpha = 0.12f),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            PhIcon("warning", sizeDp = 18, tint = warningAmber, contentDescription = null)
            Text(
                (if (reconnecting) "Brew scale is reconnecting." else "Brew scale is disconnected.") +
                    " Shots stop by volume and time until it's back.",
                style = MaterialTheme.typography.bodySmall.copy(fontSize = 13.sp),
            )
        }
    }
}

/** One role's row, wired: its link, weight, status line and actions. */
@Composable
private fun ScaleRowFor(
    vm: MainViewModel,
    ui: MainUiState,
    role: ScaleRowRole,
    live: ScaleLiveValues,
    hero: Boolean,
    wide: Boolean,
    selected: Boolean,
    pulse: Boolean,
    timerRunning: Boolean,
    onTimerRunning: (Boolean) -> Unit,
    onTare: () -> Unit,
    onSettings: () -> Unit,
    onConnect: (String) -> Unit,
    vesselActions: RowVesselActions,
    modifier: Modifier,
) {
    val remote = ui.multiDevice.proxyRole == "secondary"
    val link = ui.scaleLink(role)
    val connected = link == ScaleLink.CONNECTED
    val brew = role == ScaleRowRole.BREW
    val view = ui.scaleRoleView(role.core)
    val meta = if (remote) {
        listOf(view.identity, "Hub").joinToString(" · ")
    } else if (brew) {
        rowMeta(ui.scaleName ?: ui.rememberedScaleName, ui.rememberedScaleAddress, ui.scaleBatteryPercent, connected)
    } else {
        rowMeta(ui.doseScale.rememberedName, ui.doseScale.rememberedAddress, ui.doseScale.battery, connected)
    }
    val (grams, stale) = rowGrams(role, link, if (brew) live.brewG else live.doseG, ui.doseFollow?.doseG)
    // The timer only for a scale that reports one (owner answer 4).
    val timerSupported = brew && connected && ui.scaleCapabilities?.reports_timer == true
    val line = if (brew) {
        val clock = if (timerSupported && (timerRunning || (live.timerMs ?: 0L) > 0L)) timerClock(live.timerMs) else null
        brewRowStatus(link, clock, live.flowGs.takeIf { ui.scaleCapabilities?.reports_flow == true })
    } else {
        doseRowStatus(ui.doseFollow, link, ui.doseScale.fillBrew, ui.weightUnit)
    }
    val timer = if (timerSupported && !remote) {
        RowTimer(
            label = timerClock(live.timerMs) ?: "0:00",
            running = timerRunning,
            onToggle = {
                if (timerRunning) vm.stopScaleTimer() else vm.startScaleTimer()
                onTimerRunning(!timerRunning)
            },
            onReset = {
                vm.resetScaleTimer()
                onTimerRunning(false)
            },
        )
    } else {
        null
    }
    // A brew scale with no dose scale weighs the dose too.
    val doseBar = brew && connected && !ui.scaleAssigned(ScaleRowRole.DOSE)
    val vessel = (if (brew) live.brewVessel else live.doseVessel).takeIf { connected }
    ScaleInstrumentRow(
        label = role.label,
        link = link,
        hero = hero,
        wide = wide,
        meta = meta,
        grams = grams,
        weightUnit = ui.weightUnit,
        stale = stale,
        weighing = !brew && ui.doseFollow?.status == coffee.crema.core.DoseFollowStatus.Weighing,
        pulse = pulse,
        line = line,
        selected = selected,
        linkAction = if (remote) null else rowLinkAction(link),
        timer = timer,
        onTare = onTare,
        onRetry = { if (brew) vm.retryReconnectNow(false) else vm.retryDoseScaleNow() },
        onReconnect = { onConnect(if (brew) "scale" else "dose-scale") },
        onSettings = onSettings,
        modifier = modifier,
        below = if (doseBar) {
            // What's in the container, when one is on the scale (#670).
            { DoseBar(ui, vessel?.grams ?: live.brewG ?: 0f) }
        } else {
            null
        },
        vessel = vessel,
        onChip = vesselActions.onChip?.let { tap -> { tap(role, vessel) } },
        onLedger = { vesselActions.onLedger(role) },
        onPick = vesselActions.onPick?.let { pick -> { pick(role) } },
        onTapWeight = { vesselActions.onTapWeight(role) },
    )
}

/** One scale in the table: head line, weight, status line, Tare (+ timer
 *  toggle and reset). A tap on the weight is Tare too, and a long press picks
 *  the container on the scale (#670), whose chip and line the row then has. */
@Composable
internal fun ScaleInstrumentRow(
    label: String,
    link: ScaleLink,
    hero: Boolean,
    wide: Boolean,
    meta: String,
    grams: Float?,
    weightUnit: String,
    stale: Boolean,
    weighing: Boolean,
    pulse: Boolean,
    line: RowStatus,
    selected: Boolean,
    linkAction: RowLinkAction?,
    timer: RowTimer?,
    onTare: () -> Unit,
    onRetry: () -> Unit,
    onReconnect: () -> Unit,
    onSettings: () -> Unit,
    modifier: Modifier = Modifier,
    below: (@Composable () -> Unit)? = null,
    vessel: VesselReadout? = null,
    onChip: (() -> Unit)? = null,
    onLedger: () -> Unit = {},
    onPick: (() -> Unit)? = null,
    onTapWeight: () -> Unit = {},
) {
    val live = link == ScaleLink.CONNECTED
    Column(
        modifier
            .background(if (selected) MaterialTheme.colorScheme.primary.copy(alpha = 0.07f) else Color.Transparent)
            .padding(start = 18.dp, end = 8.dp, top = 8.dp, bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        // Head: dot · role · meta · link action · cog
        Row(Modifier.fillMaxWidth().heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            StatusDot(link)
            Text(label, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold), maxLines = 1)
            Text(
                meta,
                style = MaterialTheme.typography.bodySmall.copy(fontSize = 12.5.sp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            when (linkAction) {
                RowLinkAction.CONNECTING -> Text("Connecting…", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
                RowLinkAction.RETRY -> TextButton(onClick = onRetry) { Text("Retry now", color = warningAmber, style = MaterialTheme.typography.labelLarge) }
                RowLinkAction.RECONNECT -> TextButton(onClick = onReconnect) { Text("Reconnect", style = MaterialTheme.typography.labelLarge) }
                null -> Unit
            }
            IconButton(onClick = onSettings, modifier = Modifier.semantics { contentDescription = "$label settings" }) {
                PhIcon("gear-six", sizeDp = 20, tint = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant, contentDescription = null)
            }
        }
        val number: @Composable () -> Unit = {
            val w = grams?.let { convertWeight(it, weightUnit) }
            val value = vessel?.number ?: w?.value ?: "--.-"
            val unit = vessel?.unit ?: w?.unit ?: if (weightUnit == "oz") "oz" else "g"
            Column(
                horizontalAlignment = if (hero) Alignment.CenterHorizontally else Alignment.Start,
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Weight(
                    value, unit, stale || vessel?.muted == true, weighing, pulse, hero, wide,
                    Modifier.clip(RoundedCornerShape(8.dp)).combinedClickable(
                        enabled = live,
                        role = Role.Button,
                        onClickLabel = "Tare ${label.lowercase()}",
                        onLongClickLabel = if (onPick != null) "Which container?" else null,
                        onLongClick = onPick,
                        onClick = onTapWeight,
                    ),
                )
                if (vessel != null) {
                    VesselChip(vessel, onChip)
                    VesselLine(vessel, onLedger, line = vessel.doseLine ?: vessel.line, maxLines = 2)
                }
            }
        }
        val status: @Composable () -> Unit = {
            // "Tare, then weigh" doesn't go with "no tare needed" (#670).
            if (vessel?.doseLine == null || line.text != TARE_THEN_WEIGH) {
                StatusLine(line, if (hero) TextAlign.Center else TextAlign.Start, Modifier.then(if (hero) Modifier.fillMaxWidth() else Modifier))
            }
        }
        val tare: @Composable (Modifier, Boolean) -> Unit = { m, filled ->
            CremaButton(
                onClick = onTare,
                enabled = live,
                variant = if (filled) CremaButtonVariant.Filled else CremaButtonVariant.Tonal,
                label = "Tare",
                modifier = m.height(48.dp),
            )
        }
        val outline = androidx.compose.foundation.BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant)
        val timerButton: @Composable () -> Unit = {
            if (timer != null) {
                // The toggle (web's aria-pressed): Start, or Stop while we
                // asked it to run; then reset, a square icon button.
                Surface(
                    selected = timer.running,
                    onClick = timer.onToggle,
                    enabled = live,
                    shape = RoundedCornerShape(999.dp),
                    color = Color.Transparent,
                    border = outline,
                    modifier = Modifier.height(48.dp).semantics {
                        contentDescription = if (timer.running) "Stop scale timer" else "Start scale timer"
                    },
                ) {
                    Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        PhIcon("timer", sizeDp = 18, contentDescription = null)
                        Text(timer.label, style = MaterialTheme.typography.labelLarge.copy(fontFamily = JetBrainsMono, fontFeatureSettings = "tnum"))
                    }
                }
                Surface(
                    onClick = timer.onReset,
                    enabled = live,
                    shape = RoundedCornerShape(14.dp),
                    color = Color.Transparent,
                    border = outline,
                    modifier = Modifier.size(48.dp).semantics { contentDescription = "Reset scale timer" },
                ) {
                    Box(contentAlignment = Alignment.Center) {
                        PhIcon("arrow-counter-clockwise", sizeDp = 18, contentDescription = null)
                    }
                }
            }
        }
        if (hero) {
            Box(Modifier.fillMaxWidth().padding(top = if (wide) 18.dp else 12.dp, bottom = 4.dp), contentAlignment = Alignment.Center) { number() }
            status()
            Spacer(Modifier.height(if (wide) 14.dp else 28.dp))
            Row(Modifier.fillMaxWidth().padding(end = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                tare(Modifier.weight(1f), true)
                timerButton()
            }
            below?.let { Box(Modifier.padding(end = 10.dp, top = 6.dp)) { it() } }
        } else if (timer != null) {
            // Room for the timer: the actions go under the reading.
            number()
            status()
            Row(Modifier.padding(top = 4.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                tare(Modifier, false)
                timerButton()
            }
            below?.let { Box(Modifier.padding(end = 10.dp, top = 6.dp)) { it() } }
        } else {
            Row(Modifier.fillMaxWidth().padding(end = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    number()
                    status()
                }
                tare(Modifier, false)
            }
            below?.let { Box(Modifier.padding(end = 10.dp, top = 6.dp)) { it() } }
        }
    }
}

@Composable
private fun StatusDot(link: ScaleLink) {
    val tel = CremaTheme.telemetry
    val color = when (link) {
        ScaleLink.CONNECTED -> tel.success
        ScaleLink.RECONNECTING -> warningAmber
        ScaleLink.CONNECTING -> MaterialTheme.colorScheme.primary
        ScaleLink.DISCONNECTED -> MaterialTheme.colorScheme.outline
    }
    // Blinks only while a link is coming up; reduced motion keeps it still.
    val busy = link == ScaleLink.CONNECTING || link == ScaleLink.RECONNECTING
    val alpha = if (busy && !reducedMotion()) {
        val t = rememberInfiniteTransition(label = "scale-dot")
        val a by t.animateFloat(1f, 0.35f, infiniteRepeatable(tween(700), RepeatMode.Reverse), label = "scale-dot-alpha")
        a
    } else {
        1f
    }
    Box(Modifier.size(8.dp).alpha(alpha).clip(CircleShape).background(color))
}

/** The system's "Remove animations" (animator duration scale 0). */
@Composable
private fun reducedMotion(): Boolean {
    val resolver = androidx.compose.ui.platform.LocalContext.current.contentResolver
    return androidx.compose.runtime.remember(resolver) {
        android.provider.Settings.Global.getFloat(resolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    }
}

/** Amber for a link that is away (the theme's weight amber, as web's --warning). */
private val warningAmber: Color @Composable get() = CremaTheme.telemetry.weight

/** The weight: digits + unit on one baseline. "--.-" with no reading. */
@Composable
private fun Weight(value: String, unit: String, stale: Boolean, weighing: Boolean, pulse: Boolean, hero: Boolean, wide: Boolean, modifier: Modifier = Modifier) {
    val base = when {
        stale -> MaterialTheme.colorScheme.outline
        weighing -> MaterialTheme.colorScheme.onSurface.copy(alpha = 0.6f)
        else -> MaterialTheme.colorScheme.onSurface
    }
    // On Tare the number turns copper for about half a second.
    val color by animateColorAsState(if (pulse) MaterialTheme.colorScheme.primary else base, tween(if (reducedMotion()) 0 else 150), label = "scale-weight")
    val style = when {
        hero && wide -> CremaTheme.readout.readoutHero.copy(fontSize = 160.sp, lineHeight = 160.sp)
        hero -> CremaTheme.readout.readoutXl
        else -> CremaTheme.readout.readoutLg
    }
    Row(modifier, verticalAlignment = Alignment.Bottom) {
        Text(
            value,
            // Beside a unit with words ("g milk") on a phone, the number gives way.
            modifier = Modifier.weight(1f, fill = false),
            autoSize = TextAutoSize.StepBased(minFontSize = style.fontSize / 2, maxFontSize = style.fontSize, stepSize = 1.sp),
            style = style,
            color = color,
            maxLines = 1,
        )
        Text(
            unit,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodyLarge.copy(fontSize = if (hero) 22.sp else 16.sp, fontFamily = JetBrainsMono),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 4.dp, bottom = if (hero) 12.dp else 6.dp),
        )
    }
}

@Composable
private fun StatusLine(line: RowStatus, align: TextAlign, modifier: Modifier) {
    val tel = CremaTheme.telemetry
    val lead = line.lead?.takeIf { line.text.startsWith(it) }
    val toneColor = when (line.tone) {
        RowStatus.Tone.OK -> tel.success
        RowStatus.Tone.WARN -> warningAmber
        null -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    val text = buildAnnotatedString {
        if (lead != null) {
            withStyle(SpanStyle(color = toneColor, fontWeight = FontWeight.Medium)) { append(lead) }
            append(line.text.substring(lead.length))
        } else {
            append(line.text)
        }
    }
    Text(text, style = MaterialTheme.typography.bodySmall.copy(fontSize = 12.5.sp), color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = align, modifier = modifier)
}

/** One brew scale weighs the dose too: progress to the next cup's dose. */
@Composable
private fun DoseBar(ui: MainUiState, weightG: Float) {
    val target = ui.effectiveBrew().dose
    val known = !ui.awaitingHubValues
    val name = ui.activeProfile()?.name
    val pct = if (known && target > 0) (weightG / target).coerceIn(0.0, 1.0).toFloat() else 0f
    Surface(shape = RoundedCornerShape(12.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(if (name != null) "Dose for $name" else "Dose", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    if (known) "${convertWeight(weightG, ui.weightUnit).value} / ${formatWeight(target.toFloat(), ui.weightUnit)}" else "—",
                    style = MaterialTheme.typography.labelLarge.copy(fontFamily = JetBrainsMono, fontFeatureSettings = "tnum"),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            LinearProgressIndicator(
                progress = { pct },
                modifier = Modifier.fillMaxWidth().height(6.dp),
                strokeCap = StrokeCap.Round,
                trackColor = MaterialTheme.colorScheme.surfaceContainerHighest,
            )
        }
    }
}

/** A scale's settings, opened from its cog: a bottom sheet on the phone, the
 *  right column on the tablet. Only what the scale has; never "No settings yet". */
@Composable
internal fun ScaleSettingsBody(
    vm: MainViewModel,
    ui: MainUiState,
    role: ScaleRowRole,
    phone: Boolean,
    onConnect: (String) -> Unit,
) {
    val remote = ui.multiDevice.proxyRole == "secondary"
    val brew = role == ScaleRowRole.BREW
    val link = ui.scaleLink(role)
    val connected = link == ScaleLink.CONNECTED
    val view = ui.scaleRoleView(role.core)
    val caps = if (brew && connected) ui.scaleCapabilities else null
    // On a remote the dose scale is its hub's, and none of its settings show.
    val settingCaps = if (brew) caps else ui.doseScale.caps.takeIf { connected && !remote }
    val pad = Modifier.padding(horizontal = if (phone) 0.dp else 20.dp)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        CompositionLocalProvider(LocalSettingsRowDense provides phone) {
            if (!brew && !remote) {
                CremaSettingsRow("Fill Brew's dose", "A steady weight becomes the next shot's dose. Off: it only shows a weight.") {
                    CremaSwitch(ui.doseScale.fillBrew, vm::setDoseScaleFillBrew)
                }
                CremaSettingsRow("Tare a dosing cup", "When Crema recognizes an empty dosing cup on the dose scale, it zeroes the scale. Wait for 0 before adding beans.") {
                    CremaSwitch(ui.doseScale.tareCup, vm::setDoseScaleTareCup)
                }
                settingCaps?.avoid_auto?.let { sub ->
                    CremaSettingsRow("Avoid Auto when dosing", sub) {
                        CremaSwitch(ui.doseScale.avoidAuto, vm::setDoseScaleAvoidAuto)
                    }
                }
            }
            if (settingCaps != null && hasScaleCapabilityRows(settingCaps)) {
                SettingsGroup("On the scale", pad)
                ScaleCapabilityRows(vm, ui, settingCaps, role = role.core)
            }
            if (caps != null && showScaleButtonsSection(caps, ui.scaleModel)) {
                ScaleButtonsSection(vm, ui, phone = phone)
            }
            if (!brew && connected && ui.doseScale.caps?.buttons != null && ui.doseScale.model != null) {
                SettingsGroup("Buttons", pad)
                DoseScaleButtonsRows(vm, ui, phone = phone)
            }
        }
        SettingsGroup("Connection", pad)
        Column(pad.padding(vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(view.identity, style = MaterialTheme.typography.bodyLarge)
            val stat = buildList {
                add(view.status)
                if (connected) {
                    (if (brew) ui.scaleBatteryPercent else ui.doseScale.battery)?.let { add("$it%") }
                    (if (brew) ui.scaleFirmware else ui.doseScale.settings.firmware)?.let { add("FW $it") }
                }
            }.joinToString(" · ")
            Text(stat, style = MaterialTheme.typography.bodySmall.copy(fontFamily = JetBrainsMono), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (settingCaps?.can_power_off == true) {
            CompositionLocalProvider(LocalSettingsRowDense provides phone) {
                val copy = coffee.crema.ui.CoreCopy.scaleOffOnSleep
                val setting = if (brew) Setting.SCALE_OFF_ON_SLEEP else Setting.DOSE_SCALE_OFF_ON_SLEEP
                CremaSettingsRow(copy.title, copy.sub, gate = ui.gate(setting)) {
                    CremaSwitch(
                        if (brew) ui.scaleOffOnSleep else ui.doseScaleOffOnSleep,
                        if (brew) vm::setScaleOffOnSleep else vm::setDoseScaleOffOnSleep,
                    )
                }
            }
        }
        // Wraps: three buttons don't fit the tablet's 380 dp column on one line.
        androidx.compose.foundation.layout.FlowRow(
            pad.padding(top = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (settingCaps?.can_beep == true) CremaButton(onClick = { vm.beepScale(role.core) }, variant = CremaButtonVariant.Tonal, icon = "speaker-high", label = "Beep")
            if (brew && !remote) {
                CremaButton(onClick = vm::resetScalePeaks, enabled = connected, variant = CremaButtonVariant.Outlined, icon = "arrow-counter-clockwise", label = "Reset peak")
            }
            if (!remote) {
                val key = if (brew) "scale" else "dose-scale"
                when (link) {
                    ScaleLink.CONNECTED -> CremaButton(onClick = { onConnect(key) }, variant = CremaButtonVariant.Outlined, label = "Disconnect")
                    ScaleLink.RECONNECTING -> CremaButton(
                        onClick = { if (brew) vm.retryReconnectNow(false) else vm.retryDoseScaleNow() },
                        variant = CremaButtonVariant.Outlined,
                        label = "Retry now",
                    )
                    ScaleLink.DISCONNECTED -> CremaButton(onClick = { onConnect(key) }, enabled = ui.bluetoothOn, variant = CremaButtonVariant.Outlined, label = "Reconnect")
                    ScaleLink.CONNECTING -> Unit
                }
                if (settingCaps?.can_power_off == true && !remote) {
                    CremaButton(onClick = { vm.powerOffScale(role.core) }, variant = CremaButtonVariant.Outlined, icon = "power", danger = true, label = "Power off")
                }
            }
        }
        if (view.showAssignmentActions) {
            val key = if (brew) "scale" else "dose-scale"
            Row(pad.padding(top = 4.dp, bottom = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                CremaButton(onClick = { onConnect("choose-$key") }, enabled = view.canChooseAnother, variant = CremaButtonVariant.Text, label = "Choose another")
                CremaButton(onClick = { if (brew) vm.forgetScale() else vm.forgetDoseScale() }, enabled = view.canForget, variant = CremaButtonVariant.Text, danger = true, label = "Forget")
            }
        }
    }
}

@Composable
private fun SettingsGroup(title: String, modifier: Modifier) {
    Text(
        title,
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = modifier.padding(top = 14.dp, bottom = 4.dp),
    )
}

/** The settings' head: title, the role's job, and close (phone) or back (tablet). */
@Composable
internal fun ScaleSettingsHead(role: ScaleRowRole, back: Boolean, onClose: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (back) {
            IconButton(onClick = onClose, modifier = Modifier.semantics { contentDescription = "Back to scales" }) {
                PhIcon("arrow-left", sizeDp = 20, contentDescription = null)
            }
        }
        Column(Modifier.weight(1f)) {
            Text(role.label, style = if (back) MaterialTheme.typography.titleMedium else MaterialTheme.typography.headlineSmall)
            Text(role.job, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (!back) {
            IconButton(onClick = onClose, modifier = Modifier.semantics { contentDescription = "Close" }) {
                PhIcon("x", sizeDp = 20, contentDescription = null)
            }
        }
    }
}

/** The Scales sheet (the page's one Connect): the two scale rows, with the
 *  chooser inside the row that is pairing, and Done. */
@Composable
internal fun ScalesSheetPanel(
    ui: MainUiState,
    picker: coffee.crema.ui.ScalePairing.State?,
    onConnect: (String) -> Unit,
    onForgetScale: () -> Unit,
    onForgetDoseScale: () -> Unit,
    onRetryBrew: () -> Unit,
    onChoose: (session: Long, address: String) -> Unit,
    onRescan: (session: Long) -> Unit,
    onCancelPick: (session: Long) -> Unit,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier) {
        Row(verticalAlignment = Alignment.Top) {
            Column(Modifier.weight(1f).padding(bottom = 8.dp)) {
                Text("Scales", style = MaterialTheme.typography.headlineSmall.copy(fontSize = 21.sp))
                Text("Bluetooth · one scale or both", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            IconButton(onClick = onDone, modifier = Modifier.semantics { contentDescription = "Close" }) { PhIcon("x", sizeDp = 20, contentDescription = null) }
        }
        val chooserFor: (coffee.crema.core.ScaleRole) -> (@Composable () -> Unit)? = { role ->
            picker?.takeIf { it.role == role && ui.scaleAssignmentIdle() }?.let { p ->
                {
                    ScaleChooserList(
                        state = p,
                        onChoose = { onChoose(p.session, it) },
                        onRetry = { onRescan(p.session) },
                        onCancel = { onCancelPick(p.session) },
                    )
                }
            }
        }
        coffee.crema.ui.phone.ScaleRoleRow(
            ui, coffee.crema.core.ScaleRole.Cup, onConnect, onForgetScale, onRetryBrew,
            job = ScaleRowRole.BREW.job, chooser = chooserFor(coffee.crema.core.ScaleRole.Cup),
        )
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        coffee.crema.ui.phone.ScaleRoleRow(
            ui, coffee.crema.core.ScaleRole.Dose, onConnect, onForgetDoseScale, { onConnect("retry-dose-scale") },
            job = ScaleRowRole.DOSE.job, chooser = chooserFor(coffee.crema.core.ScaleRole.Dose),
        )
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.End) {
            CremaButton(onClick = onDone, variant = CremaButtonVariant.Text, label = "Done")
        }
    }
}

/** The scale chooser's list, for the pairing dialog and for a Scales sheet row. */
@Composable
internal fun ScaleChooserList(
    state: coffee.crema.ui.ScalePairing.State,
    onChoose: (String) -> Unit,
    onRetry: () -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
    /** In a sheet row: its own Scan again / Cancel; the dialog has buttons. */
    inline: Boolean = true,
) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (state.scanning) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                androidx.compose.material3.CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                Text("Looking for nearby scales…", style = MaterialTheme.typography.bodyMedium)
            }
        } else if (state.candidates.isEmpty() && state.message == null) {
            Text("No available scales found. Turn on your scale and try again.", style = MaterialTheme.typography.bodyMedium)
        }
        state.message?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
        for (candidate in state.candidates) {
            val label = scaleLabel(candidate.name, candidate.address)
            val duplicate = state.candidates.count { scaleLabel(it.name, it.address) == label } > 1
            Surface(
                onClick = { onChoose(candidate.address) },
                enabled = candidate.available,
                shape = RoundedCornerShape(12.dp),
                color = MaterialTheme.colorScheme.surfaceContainerHighest,
                modifier = Modifier.fillMaxWidth().alpha(if (candidate.available) 1f else 0.5f),
            ) {
                Column(Modifier.padding(horizontal = 14.dp, vertical = 10.dp)) {
                    Text(if (duplicate) "${candidate.name} · ${candidate.address}" else label, style = MaterialTheme.typography.bodyMedium)
                    if (!candidate.available) {
                        Text(candidate.unavailableReason ?: "Unavailable right now", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
        if (inline) {
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (!state.scanning) CremaButton(onClick = onRetry, variant = CremaButtonVariant.Text, label = "Scan again")
                CremaButton(onClick = onCancel, variant = CremaButtonVariant.Text, label = "Cancel")
            }
        }
    }
}

/** The tablet's settings column width (scale-page-redesign.md: 380 dp). */
internal val ScaleSettingsColumnWidth: Dp = 380.dp

/** A settings column for the tablet: head with back, then the scrolling body. */
@Composable
internal fun ColumnScope.ScaleSettingsColumnContent(
    vm: MainViewModel,
    ui: MainUiState,
    role: ScaleRowRole,
    onClose: () -> Unit,
    onConnect: (String) -> Unit,
) {
    Box(Modifier.padding(start = 8.dp, end = 16.dp, top = 8.dp)) { ScaleSettingsHead(role, back = true, onClose = onClose) }
    Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
        ScaleSettingsBody(vm, ui, role, phone = false, onConnect = onConnect)
        Spacer(Modifier.height(16.dp))
    }
}

/**
 * The Scale tab, stateful: the table, the Scales sheet, the settings (sheet
 * on the phone, a column beside the table on the tablet) and the tare pulse.
 */
@Composable
internal fun ScaleTabContent(
    vm: MainViewModel,
    ui: MainUiState,
    wide: Boolean,
    onConnect: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    // Closes on its own when brewing starts (the Devices sheet's rule).
    val scalesOpen = coffee.crema.ui.phone.rememberDevicesSheetOpen(ui)
    var settingsFor by remember { mutableStateOf<ScaleRowRole?>(null) }
    val roles = ui.assignedScaleRoles()
    // A forgotten scale's settings close with its row.
    val open = settingsFor?.takeIf { it in roles }
    // Overlays close when brewing starts: never cover Stop. The tablet's
    // column covers nothing, so it stays.
    val brewing = ui.scaleAssignmentBusy()
    LaunchedEffect(brewing) { if (brewing && !wide) settingsFor = null }
    var pulse by remember { mutableStateOf<ScaleRowRole?>(null) }
    LaunchedEffect(pulse) {
        if (pulse != null) {
            delay(500)
            pulse = null
        }
    }
    val onTare: (ScaleRowRole) -> Unit = { role ->
        pulse = role
        if (role == ScaleRowRole.BREW) vm.tareScale() else vm.tareDoseScale()
    }
    // ── The container on each scale (#670) ──
    val vesselSheet = rememberVesselSheet(ui)
    val vesselActions = RowVesselActions(
        onChip = if (!ui.picksVessels) null else { role, vessel -> onVesselChip(vm, ui, role.core, vessel) { vesselSheet.open(VesselSheet.Kind.PICKER, role.core) } },
        onLedger = { role -> vesselSheet.open(VesselSheet.Kind.LEDGER, role.core) },
        onPick = if (!ui.picksVessels) null else { role -> vesselSheet.open(VesselSheet.Kind.PICKER, role.core) },
        // The Tare button is as it was: the core decides.
        onTapWeight = { role -> if (role == ScaleRowRole.BREW && ui.cupScaleBusy) vm.sayTareRefused() else onTare(role) },
    )
    // The Containers sheet: null closed, else the one to edit (or a new one).
    var containerSheet by remember { mutableStateOf<ContainerToEdit?>(null) }
    LaunchedEffect(brewing) { if (brewing) containerSheet = null }
    val containers: @Composable () -> Unit = {
        if (ui.vesselsHere) {
            Spacer(Modifier.height(12.dp))
            ContainersCard(ui, onAdd = { containerSheet = ContainerToEdit(null) }, onEdit = { containerSheet = ContainerToEdit(it) })
        }
    }
    val onSettings: (ScaleRowRole) -> Unit = { role -> settingsFor = if (wide && open == role) null else role }
    val table: @Composable (Modifier) -> Unit = { m ->
        LiveReadouts(vm.live) { live ->
            ScalesTab(
                vm = vm,
                ui = ui,
                live = ScaleLiveValues(
                    live.scaleWeightG, ui.doseReadingG(live), live.scaleFlowGPerS, live.scaleTimerMs,
                    brewVessel = rememberVessel(ui, live, coffee.crema.core.ScaleRole.Cup),
                    doseVessel = rememberVessel(ui, live, coffee.crema.core.ScaleRole.Dose),
                ),
                wide = wide,
                selected = if (wide) open else null,
                pulse = pulse,
                onTare = onTare,
                onSettings = onSettings,
                onOpenScales = { scalesOpen.value = true },
                onConnect = onConnect,
                modifier = m,
                vesselActions = vesselActions,
            )
        }
    }
    if (wide) {
        Row(modifier, horizontalArrangement = Arrangement.spacedBy(20.dp)) {
            Column(Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollState())) {
                table(Modifier.fillMaxWidth())
                containers()
            }
            open?.let { role ->
                CremaCard(Modifier.width(ScaleSettingsColumnWidth).fillMaxHeight(), shape = RoundedCornerShape(20.dp)) {
                    ScaleSettingsColumnContent(vm, ui, role, onClose = { settingsFor = null }, onConnect = onConnect)
                }
            }
        }
    } else {
        Column(modifier.verticalScroll(rememberScrollState())) {
            table(Modifier.fillMaxWidth())
            containers()
            Spacer(Modifier.height(24.dp))
        }
        open?.let { role -> ScaleSettingsSheet(vm, ui, role, onConnect, onDismiss = { settingsFor = null }) }
    }
    VesselSheets(
        vm, ui, vesselSheet.shown,
        onTare = { role -> onTare(if (role == coffee.crema.core.ScaleRole.Dose) ScaleRowRole.DOSE else ScaleRowRole.BREW) },
        onEdit = {}, // Already here: the Containers card is under the table.
        onClose = { vesselSheet.sheet = null },
    )
    containerSheet?.let { open -> ContainerSheet(vm, ui, open.container, wide, onClose = { containerSheet = null }) }
    if (scalesOpen.value) ScalesSheet(vm, ui, wide, onConnect, onDismiss = { scalesOpen.value = false })
}

/** The Containers sheet's subject: a stored container, or null for a new one. */
private class ContainerToEdit(val container: coffee.crema.core.Container?)

/** The phone's settings sheet for one scale; the live weights stay above it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ScaleSettingsSheet(vm: MainViewModel, ui: MainUiState, role: ScaleRowRole, onConnect: (String) -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = MaterialTheme.colorScheme.surfaceContainerHigh) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 20.dp)) {
            ScaleSettingsHead(role, back = false, onClose = onDismiss)
            ScaleSettingsBody(vm, ui, role, phone = true, onConnect = onConnect)
        }
    }
}

/** The Scales sheet: a bottom sheet, 640 dp wide on the tablet. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ScalesSheet(vm: MainViewModel, ui: MainUiState, wide: Boolean, onConnect: (String) -> Unit, onDismiss: () -> Unit) {
    // While open, the chooser shows inside its row, not as a dialog.
    DisposableEffect(Unit) {
        vm.scalesSheetOpen.value = true
        onDispose { vm.scalesSheetOpen.value = false }
    }
    val picker by vm.scalePairing.state.collectAsStateWithLifecycle()
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetMaxWidth = if (wide) 640.dp else BottomSheetDefaults.SheetMaxWidth,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        ScalesSheetPanel(
            ui = ui,
            picker = picker,
            onConnect = onConnect,
            onForgetScale = vm::forgetScale,
            onForgetDoseScale = vm::forgetDoseScale,
            onRetryBrew = { vm.retryReconnectNow(false) },
            onChoose = { session, address -> vm.scalePairing.choose(session, address) },
            onRescan = vm::rescanScales,
            onCancelPick = vm::cancelScalePairing,
            onDone = onDismiss,
            modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 20.dp),
        )
    }
}
