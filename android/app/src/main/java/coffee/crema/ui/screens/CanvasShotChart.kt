package coffee.crema.ui.screens

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.ActivityInfo
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import coffee.crema.core.BehindPoint
import coffee.crema.core.BehindShot
import coffee.crema.core.ShotStep
import coffee.crema.ui.components.PhIcon
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.Matrix
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.ui.TelemetrySample
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import kotlin.math.ceil
import kotlin.math.max

/*
 * CanvasShotChart — the live espresso telemetry chart, a hand-rolled Canvas port
 * of the web shell's uPlot LiveChart (web/src/lib/components/brew/LiveChart.svelte).
 * Replaced Vico app-wide: Canvas owns the value→pixel transform, so the dual-axis
 * relabel, channel-coloured curves, and the playhead are all just arithmetic.
 *
 * THE DESIGN (from uPlot): ONE shared y-scale. pressure(bar)/flow(ml·s) plot raw
 * (≈0–10); temp(°C)/weight(g)/volume(ml) plot ÷10 (93 °C→9.3, 36 g→3.6). The
 * LEFT axis labels the scale as-is (bar / ml·s); the RIGHT axis labels the same
 * ticks ×10 (°C / g). y grows from 10 (+0.3 headroom), capped by the per-channel
 * [CHART_PLOT_MAX] clamp (issue #35), x from 60 s. Solid
 * horizontal grid (off the left axis) + dashed vertical grid; the dashed pressure
 * setpoint rides along when pressure is shown; a faded copper "now" line + a
 * per-channel end-dot when [live].
 *
 * Channels + transforms mirror the toggle set in Quick Controls (the same keys
 * the web uses). `available` gates the nullable scale-only channels so a missing
 * channel is dropped, never drawn as a flat zero.
 */
private class CanvasChannel(
    val key: String,
    val color: Color,
    val widthDp: Float,
    val dashed: Boolean = false,
    val alpha: Float = 1f,
    /** Drop the channel when no sample carries it (vs. drawing a flat zero). */
    val available: (List<TelemetrySample>) -> Boolean = { true },
    /** Applies the plot transform (raw, ÷10, clamp); null = no value at this sample. */
    val valueOf: (TelemetrySample) -> Float?,
)

/**
 * Ceiling for every plotted value, shared with the web chart (issue #35). The
 * DE1's own channels can't exceed it (pressure/flow decode from `u16/4096`,
 * max ≈16; temps ÷10 sit ≤ ~10.3) — but the scale-fed channels (weight ÷10,
 * weight-flow) are unbounded, so a single BLE spike (e.g. a 30 000 g misread)
 * used to blow the shared y-axis for the whole shot. Clamping at the plot
 * transform pegs an errant sample at the ceiling instead; sane data is
 * untouched. Negative readings (cup lifted mid-shot) peg at the 0 floor.
 */
private const val CHART_PLOT_MAX = 16f

private fun Float.plotClamped(): Float = coerceIn(0f, CHART_PLOT_MAX)

@Composable
fun CanvasShotChart(
    samples: List<TelemetrySample>,
    enabledChannels: Set<String>,
    modifier: Modifier = Modifier,
    live: Boolean = true,
    scrub: ChartScrubState? = null,
    /** Where a press of the scale's button stopped the shot, ms into it: a
     *  small dashed mark there (scale-buttons.md). Null = none. */
    buttonStopAtMs: Long? = null,
    /** "Smooth pressure curve" (X8, #630): draw the core's trailing mean of
     *  the pressure, as web's live chart does. */
    smoothPressure: Boolean = false,
    /** History's step lines: one where each step began, its name and what ended it on top. */
    steps: List<ShotStep> = emptyList(),
    /** An earlier shot, wide and faint under the lines: its pressure, flow and
     *  weight, each with its own toggle. Only its length counts, for the time axis. */
    behind: BehindShot? = null,
) {
    val raw = samples
    @Suppress("NAME_SHADOWING")
    val samples = if (smoothPressure) remember(raw) { smoothedPressure(raw) } else raw
    val tel = CremaTheme.telemetry
    val gridColor = MaterialTheme.colorScheme.outlineVariant
    val labelColor = MaterialTheme.colorScheme.onSurfaceVariant
    val nowColor = MaterialTheme.colorScheme.primary
    // ~12+ distinct labels are measured per draw; the default 8-entry LRU
    // thrashed into a fresh text layout per gridline per frame (review #37).
    val textMeasurer = rememberTextMeasurer(cacheSize = 64)
    val labelStyle = remember(labelColor) { TextStyle(color = labelColor, fontSize = 10.sp, fontFamily = JetBrainsMono) }

    val nameColor = MaterialTheme.colorScheme.onSurface
    val nameFont = MaterialTheme.typography.labelSmall.fontFamily
    val stepNameStyle = remember(nameColor, nameFont) { TextStyle(color = nameColor, fontSize = 10.sp, fontFamily = nameFont) }

    // Fixed channel order + plot transforms (temp/weight/volume ride the ÷10 scale).
    // Remembered (keyed on the theme) so the 8 specs + their lambdas aren't
    // reallocated on every telemetry frame (~25 Hz during a shot).
    val channels = remember(tel) {
        listOf(
        CanvasChannel("pressure", tel.pressure, 2.6f) { it.pressure.plotClamped() },
        CanvasChannel("flow", tel.flow, 2.2f) { it.flow.plotClamped() },
        CanvasChannel("headTemp", tel.temp, 2.2f) { (it.headTemp / 10f).plotClamped() },
        CanvasChannel("mixTemp", tel.temp2, 1.5f) { (it.mixTemp / 10f).plotClamped() },
        CanvasChannel("weight", tel.weight, 2.2f, available = { s -> s.any { it.weight != null } }) { it.weight?.div(10f)?.plotClamped() },
        CanvasChannel("weightFlow", tel.weight2, 1.5f, available = { s -> s.any { it.weightFlow != null } }) { it.weightFlow?.plotClamped() },
        CanvasChannel("dispensedVolume", tel.flow2, 1.5f) { (it.dispensedVolume / 10f).plotClamped() },
        CanvasChannel(
            "resistance",
            tel.pressure2,
            1.5f,
            available = { s -> s.any { (it.resistanceWeight ?: it.resistance) != null } },
        ) { ((it.resistanceWeight ?: it.resistance) ?: 0f).coerceIn(0f, 10f) },
        )
    }
    // The dashed pressure setpoint rides along whenever pressure is shown (web parity).
    val setpoint = remember(tel) {
        CanvasChannel("setPressure", tel.pressure, 1.2f, dashed = true, alpha = 0.6f) { it.setGroupPressure.plotClamped() }
    }
    // Remembered (review #37): a history chart's samples are static, so
    // this used to re-filter + O(n)-scan availability on every recomposition
    // for nothing. Live charts key-change per tick, same cost as before.
    val active = remember(samples, enabledChannels, setpoint) {
        buildList {
            addAll(channels.filter { it.key in enabledChannels && it.available(samples) })
            if ("pressure" in enabledChannels) add(setpoint)
        }
    }

    // X-window TARGET: auto-grows with the shot (de1app-style). LIVE snaps up in
    // clean 10 s steps (10→20→30…); a finished shot fits its length to 5 s. Floor 10 s.
    val targetXMax = shotChartXMaxSec(samples, live, behind)
    // Ease each live step over 300 ms (reaprime-style) so the window glides instead
    // of snapping; a finished shot is static, so it takes the target directly.
    // Read INSIDE the Canvas draw lambda (review #37): reading the animated
    // value at composition scope recomposed this whole composable on every
    // frame of the 300 ms tween; a draw-phase read only redraws.
    val animatedXMax = animateFloatAsState(
        targetValue = targetXMax,
        animationSpec = tween(durationMillis = 300),
        label = "shotChartXMax",
    )

    val behindPaths = remember(behind, enabledChannels, tel) { behindLines(behind, enabledChannels, tel).map(::BehindPath) }
    val behindAlpha = remember { coffee.crema.core.behindAlpha() }

    Canvas(modifier) {
        val xMax = if (live) animatedXMax.value else targetXMax
        val padL = ChartPadLeft.toPx()
        val padR = ChartPadRight.toPx()
        val padT = (if (steps.isEmpty()) 8.dp else StepLabelsHeight).toPx()
        val padB = 16.dp.toPx()
        val plotL = padL
        val plotR = size.width - padR
        val plotT = padT
        val plotB = size.height - padB
        val plotW = (plotR - plotL).coerceAtLeast(1f)
        val plotH = (plotB - plotT).coerceAtLeast(1f)

        // y floors at 10 + 0.3 headroom; xMax is the animated x-window from above.
        var dataMax = 0f
        samples.forEach { s -> active.forEach { ch -> ch.valueOf(s)?.let { if (it > dataMax) dataMax = it } } }
        val yMax = max(10f, ceil(dataMax + 0.3f))

        fun xPx(tSec: Float) = plotL + (tSec / xMax) * plotW
        fun yPx(v: Float) = plotB - (v / yMax) * plotH

        // The earlier shot first, under the grid and every line. The y scale is
        // the live data's: what is over its top is cut off.
        if (behindPaths.isNotEmpty()) clipRect(plotL, plotT, plotR, plotB) {
            val stroke = Stroke(8.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round)
            behindPaths.forEach { drawPath(it.at(plotL, plotB, plotW / xMax, plotH / yMax), it.color, alpha = behindAlpha, style = stroke) }
        }

        // Horizontal gridlines + left (raw) / right (×10) axis labels, step 2.
        var yv = 0
        while (yv <= yMax.toInt()) {
            val y = yPx(yv.toFloat())
            drawLine(gridColor, Offset(plotL, y), Offset(plotR, y), strokeWidth = 1f)
            val lt = textMeasurer.measure("$yv", labelStyle)
            drawText(lt, topLeft = Offset(plotL - lt.size.width - 4.dp.toPx(), y - lt.size.height / 2f))
            val rt = textMeasurer.measure("${yv * 10}", labelStyle)
            drawText(rt, topLeft = Offset(plotR + 4.dp.toPx(), y - rt.size.height / 2f))
            yv += 2
        }

        // Vertical dashed gridlines + elapsed-second labels.
        val step = if (xMax <= 90f) 10 else if (xMax <= 180f) 20 else 30
        val vDash = PathEffect.dashPathEffect(floatArrayOf(2.dp.toPx(), 4.dp.toPx()))
        var tv = step
        while (tv < xMax) {
            val x = xPx(tv.toFloat())
            drawLine(gridColor, Offset(x, plotT), Offset(x, plotB), strokeWidth = 1f, pathEffect = vDash)
            val ltxt = textMeasurer.measure("${tv}s", labelStyle)
            drawText(ltxt, topLeft = Offset(x - ltxt.size.width / 2f, plotB + 2.dp.toPx()))
            tv += step
        }

        steps.forEach { step ->
            val from = xPx(step.startMs.toFloat() / 1000f).coerceIn(plotL, plotR)
            val to = xPx(step.endMs.toFloat() / 1000f).coerceIn(plotL, plotR)
            if (step.startMs > 0u) {
                drawLine(
                    labelColor.copy(alpha = 0.45f),
                    Offset(from, plotT - 4.dp.toPx()),
                    Offset(from, plotB),
                    strokeWidth = 1.dp.toPx(),
                    pathEffect = PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 4.dp.toPx())),
                )
            }
            // In its step's width, cut short; left out where not even that fits.
            val room = (to - from - 4.dp.toPx()).toInt()
            if (room >= 16.dp.toPx()) {
                fun label(text: String, style: TextStyle, top: Dp) {
                    val laid = textMeasurer.measure(
                        text, style, overflow = TextOverflow.Ellipsis, maxLines = 1, constraints = Constraints(maxWidth = room),
                    )
                    drawText(laid, topLeft = Offset((from + to - laid.size.width) / 2f, top.toPx()))
                }
                label(step.name, stepNameStyle, 0.dp)
                step.short?.let { label(it, labelStyle, 13.dp) }
            }
        }

        // Channel curves — a polyline per channel; a null value breaks the line.
        val lineDash = PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 3.dp.toPx()))
        if (samples.size >= 2) {
            active.forEach { ch ->
                val path = Path()
                var started = false
                samples.forEach { s ->
                    val v = ch.valueOf(s)
                    if (v == null) {
                        started = false
                        return@forEach
                    }
                    val x = xPx(s.elapsedMs / 1000f)
                    val y = yPx(v)
                    if (!started) {
                        path.moveTo(x, y)
                        started = true
                    } else {
                        path.lineTo(x, y)
                    }
                }
                drawPath(
                    path,
                    color = ch.color.copy(alpha = ch.alpha),
                    style = Stroke(
                        width = ch.widthDp.dp.toPx(),
                        pathEffect = if (ch.dashed) lineDash else null,
                    ),
                )
            }
        }

        // "Now" marker — faded copper vertical line at the latest sample + a
        // per-channel end-dot on each solid curve (uPlot's markerPlugin). Live only.
        if (live && samples.isNotEmpty()) {
            val last = samples.last()
            val nx = xPx(last.elapsedMs / 1000f)
            drawLine(
                nowColor.copy(alpha = 0.7f),
                Offset(nx, plotT),
                Offset(nx, plotB),
                strokeWidth = 1.5.dp.toPx(),
            )
            active.forEach { ch ->
                if (!ch.dashed) {
                    ch.valueOf(last)?.let { v ->
                        drawCircle(ch.color, radius = 3.5.dp.toPx(), center = Offset(nx, yPx(v)))
                    }
                }
            }
        }

        // The scale button's stop: a dashed copper line and a small tag.
        buttonStopAtMs?.let { at ->
            val bx = xPx(at / 1000f).coerceIn(plotL, plotR)
            drawLine(
                nowColor,
                Offset(bx, plotT),
                Offset(bx, plotB),
                strokeWidth = 1.dp.toPx(),
                pathEffect = PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 3.dp.toPx())),
            )
            val tag = textMeasurer.measure("stop \u00b7 scale", labelStyle.copy(color = nowColor))
            val tx = (bx - tag.size.width - 3.dp.toPx()).coerceAtLeast(plotL)
            drawText(tag, topLeft = Offset(tx, plotT))
        }

        // The readout's marker (#298): read here, in the draw phase, so a drag
        // only redraws this canvas.
        samples.getOrNull(scrub?.index ?: -1)?.let { s ->
            val sx = xPx(s.elapsedMs / 1000f)
            drawLine(nowColor, Offset(sx, plotT), Offset(sx, plotB), strokeWidth = 1.5.dp.toPx())
            active.forEach { ch ->
                if (!ch.dashed) {
                    ch.valueOf(s)?.let { v ->
                        drawCircle(ch.color, radius = 3.5.dp.toPx(), center = Offset(sx, yPx(v)))
                    }
                }
            }
        }
    }
}

/** Room above the plot for the step names and what ended them. */
private val StepLabelsHeight = 32.dp

/** The plot's horizontal insets, for the axis labels; scrub gestures need them too. */
internal val ChartPadLeft = 30.dp
internal val ChartPadRight = 34.dp

/**
 * [samples] with the pressure the core smooths (`de1_domain::smooth_pressure`,
 * a trailing mean over five samples; X8, #630). Web's live chart draws the
 * same line. A failed core call leaves the samples as they are.
 */
internal fun smoothedPressure(
    samples: List<TelemetrySample>,
    core: (List<Double?>) -> List<Double?> = { coffee.crema.core.smoothPressure(it) },
): List<TelemetrySample> {
    if (samples.size < 2) return samples
    val smoothed = runCatching { core(samples.map { it.pressure.toDouble() }) }.getOrNull()
        ?.takeIf { it.size == samples.size } ?: return samples
    return samples.mapIndexed { i, s -> smoothed[i]?.let { s.copy(pressure = it.toFloat()) } ?: s }
}

/** One line of the shot behind, in seconds and the shared scale; a null breaks it. */
internal class BehindLine(val channel: String, val color: Color, val points: List<Pair<Float, Float?>>)

/** [line] as a path, kept: only another scale or plot moves it. */
private class BehindPath(line: BehindLine) {
    val color = line.color

    /** In seconds and scale units. */
    private val unit = Path().apply {
        var pen = false
        line.points.forEach { (tSec, v) ->
            if (v != null) { if (pen) lineTo(tSec, v) else moveTo(tSec, v) }
            pen = v != null
        }
    }
    private val drawn = Path()
    private var scale: List<Float>? = null

    /** From the plot's bottom left corner, at [perSec] and [perUnit] px. */
    fun at(left: Float, bottom: Float, perSec: Float, perUnit: Float): Path {
        val now = listOf(left, bottom, perSec, perUnit)
        if (now != scale) {
            scale = now
            drawn.reset()
            drawn.addPath(unit)
            drawn.transform(Matrix().apply { translate(left, bottom); scale(perSec, -perUnit) })
        }
        return drawn
    }
}

internal fun behindLines(behind: BehindShot?, enabled: Set<String>, tel: coffee.crema.ui.theme.CremaTelemetryColors): List<BehindLine> {
    val points = behind?.points?.takeIf { it.isNotEmpty() } ?: return emptyList()
    fun line(channel: String, color: Color, of: (BehindPoint) -> Float?) =
        BehindLine(channel, color, points.map { it.tMs.toLong() / 1000f to of(it) }).takeIf { channel in enabled }
    return listOfNotNull(
        line("pressure", tel.pressure) { it.pressure },
        line("flow", tel.flow) { it.flow },
        line("weight", tel.weight) { p -> p.weight?.div(10f) },
    )
}

/** The x-window for [samples] and the shot [behind] them: 10 s steps when live, fitted to 5 s when finished. Floor 10 s. */
internal fun shotChartXMaxSec(samples: List<TelemetrySample>, live: Boolean, behind: BehindShot? = null): Float {
    val lastSec = max(samples.lastOrNull()?.elapsedMs ?: 0L, behind?.points?.lastOrNull()?.tMs?.toLong() ?: 0L) / 1000f
    return if (live) max(10f, ceil(lastSec / 10f) * 10f) else max(10f, ceil(lastSec / 5f) * 5f)
}

/**
 * Wraps a shot chart with tap-to-enlarge (issue #11): the inline chart shows a
 * corner "expand" affordance and opens the same chart in a full-screen dialog on
 * tap. `chart` is rendered inline AND in the dialog, so a live chart keeps
 * updating in both (it re-reads the same telemetry state on recomposition).
 */
/** Set by the activity root — hands a deep [EnlargeableChart]'s chart up to the
 *  root-level [ChartExpandOverlay]. The overlay lives in the main window on
 *  purpose: a Compose `Dialog` here has its window torn down by the
 *  expand-to-landscape config-change, which dismisses it and bounces the
 *  orientation straight back to portrait. */
val LocalChartExpander = staticCompositionLocalOf<(ExpandedChart?) -> Unit> { {} }

/** What [ChartExpandOverlay] shows. A [scrubbable] chart uses taps itself, so the
 *  overlay won't close on one; it brings its own close control. */
class ExpandedChart(val scrubbable: Boolean, val content: @Composable (Modifier) -> Unit)

@Composable
fun EnlargeableChart(
    modifier: Modifier = Modifier,
    scrubbable: Boolean = false,
    /** Over the chart once it is enlarged: what the card says above it. */
    enlargedHead: (@Composable () -> Unit)? = null,
    chart: @Composable (Modifier) -> Unit,
) {
    val expand = LocalChartExpander.current
    // No permanent expand chip and no plot inset: the chip cost the chart
    // 30 dp of height (and before that sat on the y-axis). The whole chart
    // is the tap target; discoverability is a one-shot fading hint that
    // OVERLAYS the plot (below the curves' usual path) instead of resizing
    // it, shown once per app session then never again.
    var showHint by remember { mutableStateOf(!chartExpandHintShown) }
    val hintAlpha by animateFloatAsState(
        targetValue = if (showHint) 1f else 0f,
        animationSpec = tween(durationMillis = 450),
        label = "chartHintAlpha",
    )
    if (showHint) {
        LaunchedEffect(Unit) {
            chartExpandHintShown = true
            kotlinx.coroutines.delay(2_800)
            showHint = false
        }
    }
    Box(modifier.clickable { expand(ExpandedChart(scrubbable) { m -> if (enlargedHead == null) chart(m) else Column(m) { enlargedHead(); chart(Modifier.weight(1f).fillMaxWidth()) } }) }) {
        chart(Modifier.fillMaxSize())
        if (hintAlpha > 0f) {
            Surface(
                shape = CircleShape,
                color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.9f),
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = 8.dp)
                    .alpha(hintAlpha),
            ) {
                Row(
                    Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    PhIcon("arrows-out", sizeDp = 12, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(
                        "Tap to expand",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

/** One-shot, session-scoped teaching flag for the chart's tap-to-expand —
 *  deliberately NOT persisted: a brief reminder once per launch is cheap,
 *  and it saves a prefs field for what is pure onboarding chrome. */
private var chartExpandHintShown = false

/** The fullscreen expanded chart, hosted by the activity root so it survives the
 *  phone's expand-to-landscape rotation (see [LocalChartExpander]). A phone rotates
 *  to landscape — a wide chart is cramped stretched vertically — restoring the prior
 *  orientation on close; a tablet is already wide, so it just goes fullscreen. Needs
 *  the manifest's `configChanges` so the rotation recomposes, not recreates. */
@Composable
fun ChartExpandOverlay(
    chart: ExpandedChart,
    onClose: () -> Unit,
) {
    val context = LocalContext.current
    // Latch phone-ness at open time: screenWidthDp jumps >600 the instant we're in
    // landscape, so re-reading it would flip the guard mid-rotation.
    val widthDp = coffee.crema.ui.windowContentDpSize().width.value
    val startedOnPhone = remember { widthDp < 600 }
    DisposableEffect(Unit) {
        val activity = context.findActivity()
        val previous = activity?.requestedOrientation
        if (startedOnPhone && activity != null) {
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
        }
        onDispose {
            if (startedOnPhone && activity != null) {
                activity.requestedOrientation = previous ?: ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            }
        }
    }
    BackHandler(onBack = onClose)
    // Opaque full-bleed backdrop so the underlying screen doesn't show at the
    // margin. A plain chart's whole overlay is the close target (tap toggles,
    // like open); a scrubbable chart closes from its own button or system back.
    Box(
        Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .then(
                if (chart.scrubbable) {
                    Modifier.pointerInput(Unit) {}
                } else {
                    Modifier.clickable(onClickLabel = "Close expanded chart") { onClose() }
                },
            ),
    ) {
        Surface(
            modifier = Modifier.fillMaxSize().padding(16.dp),
            shape = MaterialTheme.shapes.large,
            color = MaterialTheme.colorScheme.surface,
        ) {
            Box(Modifier.fillMaxSize().padding(12.dp)) {
                // No overlay close X — it sat on the y-axis. A scrubbable chart
                // puts one in its readout bar, above the plot.
                CompositionLocalProvider(LocalChartExpandClose provides onClose) {
                    chart.content(Modifier.fillMaxSize())
                }
            }
        }
    }
}

/** Unwrap a Compose [Context] to its host [Activity] (or null) — needed to drive
 *  `requestedOrientation` for the expand-to-landscape chart. */
private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
