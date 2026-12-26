package coffee.crema.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.drawText
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import coffee.crema.core.TimeToReadyView
import coffee.crema.core.TtrCopy
import coffee.crema.core.TtrStatus
import coffee.crema.core.TtrTick
import coffee.crema.core.celsiusToFahrenheit
import kotlinx.coroutines.delay

/*
 * Time to ready on Android (#671): while the DE1 heats after a wake, when it
 * will be ready. The core decides everything — the session, the estimate, the
 * countdown, the learning (`de1-app/src/warmup.rs`) — and words it
 * (`de1_domain::time_to_ready_copy`, conformance-pinned with web). It sends a
 * view every 10 s or so; a card on screen counts the seconds in between with
 * the core's own rule ([rememberTtrTick], #1485).
 */

/** The tablet timer card's test tag while it shows the time to ready. */
const val TTR_CARD_TAG = "ttr-card"

/** The progress bar's test tag. */
const val TTR_BAR_TAG = "ttr-bar"

/** The heater's amber, the phone badge's Heating colour. */
val HeatingAmber = Color(0xFFDBA764)

/** The core's words for [view]; null with no view, Inactive, or a failed call. */
fun timeToReadyCopy(view: TimeToReadyView?): TtrCopy? {
    if (view == null || view.status == TtrStatus.Inactive) return null
    return runCatching {
        val input = coreJson.encodeToString(TimeToReadyView.serializer(), view)
        coreJson.decodeFromString(TtrCopy.serializer(), coffee.crema.core.timeToReadyCopyJson(input))
    }.getOrNull()
}

/** The core's [view] and its words [elapsedMs] after it came; null as [timeToReadyCopy]. */
fun timeToReadyTick(view: TimeToReadyView?, elapsedMs: Long): TtrTick? {
    if (view == null || view.status == TtrStatus.Inactive) return null
    return runCatching {
        val input = coreJson.encodeToString(TimeToReadyView.serializer(), view)
        val elapsed = elapsedMs.coerceIn(0L, Int.MAX_VALUE.toLong()).toUInt()
        coreJson.decodeFromString(TtrTick.serializer(), coffee.crema.core.timeToReadyTickJson(input, elapsed))
    }.getOrNull()
}

/**
 * [view], which came at [fromWallMs] on this device's clock, counted down a
 * second at a time while it's on screen: nothing runs with the card gone or
 * the app in the background, nor once the seconds are over.
 */
@Composable
fun rememberTtrTick(view: TimeToReadyView?, fromWallMs: Long?, now: () -> Long = System::currentTimeMillis): TtrTick? {
    val read = { timeToReadyTick(view, fromWallMs?.let { now() - it } ?: 0L) }
    var tick by androidx.compose.runtime.remember(view, fromWallMs) { androidx.compose.runtime.mutableStateOf(read()) }
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    androidx.compose.runtime.LaunchedEffect(view, fromWallMs, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            do {
                val shown = read()
                tick = shown
                val next = shown?.nextMs?.toLong()?.also { delay(it) }
            } while (next != null)
        }
    }
    return tick
}

/** Wall-clock ms the machine should be ready: the saver's "ready about 7:42". */
val MainUiState.timeToReadyAtWallMs: Long?
    get() = timeToReady?.secs?.let { secs -> timeToReadyFromWallMs?.plus(secs.toLong() * 1000L) }

/** The time to ready with the seconds left at [nowWallMs], for a remote: it counts on from when it gets it. */
fun MainUiState.timeToReadyAt(nowWallMs: Long): TimeToReadyView? =
    timeToReadyTick(timeToReady, timeToReadyFromWallMs?.let { nowWallMs - it } ?: 0L)?.view ?: timeToReady

/** The machine is heating after a wake (any status but Inactive and Ready). */
val TimeToReadyView.heating: Boolean
    get() = status != TtrStatus.Inactive && status != TtrStatus.Ready

/** "72° → 88°": the head and its target, for "Heating" with no estimate. */
fun ttrTemps(view: TimeToReadyView, tempUnit: String): String? {
    val head = view.headC ?: return null
    fun deg(c: Float) = "${Math.round(if (tempUnit == "F") celsiusToFahrenheit(c) else c)}°"
    val target = view.targetC ?: return deg(head)
    return "${deg(head)} → ${deg(target)}"
}

/** The line under Ready: "Warmed up in 0:33", or "Group still warming ·
 *  78° → 88°" (#1486). Empty with none. */
fun ttrWarmed(view: TimeToReadyView, copy: TtrCopy, tempUnit: String): String {
    val temps = if (copy.warmedTemps) ttrTemps(view, tempUnit) else null
    return if (temps != null) "${copy.warmed} · $temps" else copy.warmed
}

/** The 4 dp warm-up bar: how far the head has come to where the machine is ready. */
@Composable
fun TtrBar(progress: Float, modifier: Modifier = Modifier, color: Color = HeatingAmber) {
    Box(
        modifier
            .testTag(TTR_BAR_TAG)
            .fillMaxWidth()
            .height(4.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHighest),
    ) {
        Box(
            Modifier
                .fillMaxWidth(progress.coerceIn(0f, 1f))
                .fillMaxHeight()
                .clip(RoundedCornerShape(999.dp))
                .background(color),
        )
    }
}

/** The warm-up chart's test tag. */
const val WARMUP_CHART_TAG = "warmup-chart"

/** The most head readings the warm-up chart keeps (~20 min at 1.6 Hz). */
private const val WARMUP_POINTS_MAX = 2_000

/**
 * The Brew chart slot at rest while the DE1 heats after a wake (#671): the
 * live group-head temperature since the warm-up began, a dashed projection to
 * where the machine says Ready at the estimated time (on a DE1 about 10 °C
 * under the target, #1485), and the target line. The readings
 * are this composable's own, collected from [headC] as it changes.
 */
@Composable
fun WarmupChart(
    headC: Float?,
    view: TimeToReadyView,
    readyAtWallMs: Long?,
    tempUnit: String,
    modifier: Modifier = Modifier,
) {
    val points = androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateListOf<Pair<Long, Float>>() }
    androidx.compose.runtime.LaunchedEffect(headC) {
        val head = headC ?: return@LaunchedEffect
        points.add(System.currentTimeMillis() to head)
        if (points.size > WARMUP_POINTS_MAX) points.removeRange(0, points.size - WARMUP_POINTS_MAX)
    }
    val line = HeatingAmber
    val grid = MaterialTheme.colorScheme.outlineVariant
    val targetColor = MaterialTheme.colorScheme.primary
    val labelColor = MaterialTheme.colorScheme.onSurfaceVariant
    val measurer = androidx.compose.ui.text.rememberTextMeasurer()
    val labelStyle = MaterialTheme.typography.labelSmall.copy(color = labelColor)
    androidx.compose.foundation.Canvas(modifier.testTag(WARMUP_CHART_TAG)) {
        val target = view.targetC
        val first = points.firstOrNull() ?: return@Canvas
        val last = points.last()
        val end = maxOf(readyAtWallMs ?: last.first, last.first + 30_000L)
        val span = (end - first.first).coerceAtLeast(1L).toFloat()
        val temps = points.map { it.second } + listOfNotNull(target)
        val lo = temps.min() - 2f
        val hi = temps.max() + 2f
        val x = { t: Long -> (t - first.first) / span * size.width }
        val y = { c: Float -> size.height - (c - lo) / (hi - lo) * size.height }
        if (target != null) {
            drawLine(targetColor, Offset(0f, y(target)), Offset(size.width, y(target)), strokeWidth = 1.5.dp.toPx())
            val label = formatTempCompact(target, tempUnit)
            val text = measurer.measure(label, labelStyle)
            drawText(text, topLeft = Offset(size.width - text.size.width - 4.dp.toPx(), y(target) - text.size.height - 2.dp.toPx()))
        }
        drawLine(grid, Offset(0f, size.height), Offset(size.width, size.height), strokeWidth = 1.dp.toPx())
        val path = androidx.compose.ui.graphics.Path().apply {
            moveTo(x(first.first), y(first.second))
            for ((t, c) in points.drop(1)) lineTo(x(t), y(c))
        }
        drawPath(path, line, style = androidx.compose.ui.graphics.drawscope.Stroke(width = 2.dp.toPx()))
        // An older hub's view has no ready point.
        val ready = view.readyC ?: target
        if (ready != null && readyAtWallMs != null) {
            drawLine(
                line.copy(alpha = 0.7f),
                Offset(x(last.first), y(last.second)),
                Offset(x(readyAtWallMs), y(ready)),
                strokeWidth = 2.dp.toPx(),
                pathEffect = androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(8.dp.toPx(), 6.dp.toPx())),
            )
        }
    }
}

/** The remote's "Tell me when ready" button's test tag. */
const val READY_NOTIFY_TAG = "ready-notify"

/**
 * A remote's "Tell me when ready" (#671): one notification when the DE1
 * reaches Ready. The first tap asks for `POST_NOTIFICATIONS` (Android 13+);
 * refused, the button greys out. [requested] says it's armed.
 */
@Composable
fun ReadyNotifyButton(requested: Boolean, onRequest: () -> Unit, modifier: Modifier = Modifier) {
    val context = androidx.compose.ui.platform.LocalContext.current
    var granted by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(ReadyNotifier.granted(context)) }
    var refused by androidx.compose.runtime.saveable.rememberSaveable { androidx.compose.runtime.mutableStateOf(false) }
    val ask = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.RequestPermission(),
    ) { ok ->
        granted = ok
        refused = !ok
        if (ok) onRequest()
    }
    androidx.compose.material3.OutlinedButton(
        onClick = {
            if (granted) onRequest() else ask.launch(android.Manifest.permission.POST_NOTIFICATIONS)
        },
        enabled = !requested && !refused,
        modifier = modifier.testTag(READY_NOTIFY_TAG),
    ) {
        androidx.compose.material3.Text(if (requested) "We'll tell you when it's ready" else "Tell me when ready")
    }
}

/** The phone badge while the DE1 heats: the core's phone line ("Heating ·
 *  ready in 3:12"), or "Heating…" with no view yet. */
fun phoneHeatingBadge(view: TimeToReadyView?): String =
    timeToReadyCopy(view)?.phone?.takeIf { view?.heating == true && it.isNotEmpty() } ?: "Heating…"

/** [phoneHeatingBadge] on the phone's ready card, counting down. A screen
 *  reader hears the coarse words, not each second. */
@Composable
fun PhoneHeatingBadge(ttr: TimeToReadyView?, fromWallMs: Long?, style: TextStyle, now: () -> Long = System::currentTimeMillis) {
    val tick = rememberTtrTick(ttr, fromWallMs, now)
    androidx.compose.material3.Text(
        phoneHeatingBadge(tick?.view),
        Modifier.ttrSpoken(tick?.copy?.takeIf { tick.view.heating }),
        // Digits of one width, so the line stands still.
        style = style.copy(fontFeatureSettings = "tnum"),
        color = HeatingAmber,
    )
}

/** What a screen reader says for a text that counts: the core's coarse words. */
fun Modifier.ttrSpoken(copy: TtrCopy?): Modifier =
    if (copy == null || !copy.hasEta) this else semantics { contentDescription = copy.foot }

/**
 * Under the phone ready card's badge (#671): the 4 dp warm-up bar while an
 * estimate shows, [ttrWarmed] after Ready, and on a
 * remote while the DE1 heats, "Tell me when ready".
 */
@Composable
fun PhoneTtrExtras(
    ttr: TimeToReadyView?,
    heating: Boolean,
    remote: Boolean,
    requested: Boolean,
    onRequestReady: () -> Unit,
    tempUnit: String,
) {
    val copy = timeToReadyCopy(ttr)
    val progress = ttr?.progress
    if (heating && ttr != null && copy != null && progress != null && ttr.heating &&
        (copy.hasEta || ttr.status == TtrStatus.AlmostReady)
    ) {
        TtrBar(progress)
    }
    val warmed = if (ttr != null && copy != null) ttrWarmed(ttr, copy, tempUnit) else ""
    if (warmed.isNotEmpty()) {
        androidx.compose.material3.Text(
            warmed,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
    if (remote && heating) ReadyNotifyButton(requested = requested, onRequest = onRequestReady)
}

/** "Tell me when ready" is a remote's (#671): the hub's own screen is beside the machine. */
val MainUiState.offersReadyNotify: Boolean
    get() = mirror != null
