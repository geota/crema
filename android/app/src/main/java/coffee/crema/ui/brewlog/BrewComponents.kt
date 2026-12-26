package coffee.crema.ui.brewlog

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.brew.methodIcon
import coffee.crema.core.Bean
import coffee.crema.core.BrewSeries
import coffee.crema.core.Roaster
import coffee.crema.ui.components.BeanPickerDialog
import coffee.crema.ui.components.CremaSplitPill
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.theme.CremaTheme
import kotlin.math.max

/*
 * Brew Log UI primitives (issue #10) — the method mark tile that stands in
 * for a telemetry-less row's sparkline, the guided-brew weight sparkline,
 * and the detail-pane weight chart with stage boundaries. Twins of the web
 * MethodMark / MiniBrewChart / BrewSessionChart.
 */

/**
 * A history row's method mark, for a row with no curve to draw: a bare glyph
 * in a narrow slot, so the name and bean keep the width a chart would take.
 */
@Composable
fun RowMethodMark(method: String?, modifier: Modifier = Modifier) {
    Box(modifier.width(20.dp), contentAlignment = Alignment.Center) {
        PhIcon(methodIcon(method), sizeDp = 16, tint = MaterialTheme.colorScheme.primary.copy(alpha = 0.8f))
    }
}

/** A recipe's icon on a History row's badge, in place of the row's curve. */
@Composable
fun RowRecipeIcon(recipe: coffee.crema.core.RunRowView, badgeDp: Int, modifier: Modifier = Modifier) {
    Box(
        modifier
            .size(badgeDp.dp)
            .background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.045f), RoundedCornerShape(10.dp)),
        contentAlignment = Alignment.Center,
    ) {
        coffee.crema.ui.recipes.RecipeIcon(recipe.icon, recipe.method, sizeDp = 28)
    }
}

/** Tiny guided-brew weight sparkline with hairline stage ticks. */
@Composable
fun BrewSparkChart(series: BrewSeries, modifier: Modifier = Modifier) {
    val weightColor = CremaTheme.telemetry.weight
    val tickColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.18f)
    Canvas(modifier) {
        val samples = series.samples
        if (samples.size < 2) return@Canvas
        val span = max(1L, samples.last().elapsedMs).toFloat()
        val maxW = max(50f, samples.maxOf { it.weightG })
        val inset = 2.dp.toPx()
        val plotW = (size.width - inset * 2f).coerceAtLeast(1f)
        val plotH = (size.height - inset * 2f).coerceAtLeast(1f)
        series.stageMarks.filter { it.elapsedMs > 0 }.forEach { m ->
            val x = inset + (m.elapsedMs / span) * plotW
            drawLine(tickColor, start = androidx.compose.ui.geometry.Offset(x, inset), end = androidx.compose.ui.geometry.Offset(x, inset + plotH), strokeWidth = 1f)
        }
        val path = Path()
        samples.forEachIndexed { i, s ->
            val x = inset + (s.elapsedMs / span) * plotW
            val y = inset + (1f - (s.weightG / maxW).coerceIn(0f, 1f)) * plotH
            if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
        }
        drawPath(path, weightColor, style = Stroke(width = 1.5.dp.toPx()))
    }
}

/**
 * The guided-brew detail chart: the weight curve (hero) + derived pour rate,
 * alternating stage bands at the recorded boundaries. The brew sibling of
 * `CanvasShotChart` for rows whose telemetry is a `BrewSeries`.
 *
 * "Planned vs poured": when the stage marks carry the recipe's snapshotted
 * water targets, a dashed staircase ([plannedStaircase]) sits under the
 * solid weight curve, with a small in-chart legend unless [showLegend] is
 * false (a caller with its own legend row labels the dashed line there).
 */
@Composable
fun BrewSessionCanvas(
    series: BrewSeries,
    modifier: Modifier = Modifier,
    showLegend: Boolean = true,
) {
    val hasPlan = series.stageMarks.any { it.targetWaterG != null }
    if (!(hasPlan && showLegend)) {
        BrewSessionPlot(series, modifier)
        return
    }
    // The legend gets its own strip above the plot: drawn over it, it sat
    // on the flow line (which tops out at the plot's upper edge).
    Column(modifier) {
        Row(
            Modifier.padding(start = 8.dp, top = 2.dp, bottom = 2.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            PlannedLegend()
            // A brew without a scale has no poured curve to label.
            if (series.samples.isNotEmpty()) {
                LegendEntry("poured", dashed = false, color = CremaTheme.telemetry.weight)
            }
        }
        BrewSessionPlot(series, Modifier.fillMaxWidth().weight(1f))
    }
}

/** The "planned" legend entry: a short dashed swatch in the staircase colour. */
@Composable
private fun PlannedLegend(label: String = "planned") {
    LegendEntry(label, dashed = true, color = plannedColor())
}

@Composable
private fun plannedColor() = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.5f)

@Composable
private fun LegendEntry(label: String, dashed: Boolean, color: Color) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Canvas(Modifier.size(width = 16.dp, height = 6.dp)) {
            val y = size.height / 2f
            drawLine(
                color,
                start = Offset(0f, y),
                end = Offset(size.width, y),
                strokeWidth = if (dashed) 1.4.dp.toPx() else 2.dp.toPx(),
                pathEffect = if (dashed) PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 3.dp.toPx())) else null,
            )
        }
        Text(
            label,
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun BrewSessionPlot(
    series: BrewSeries,
    modifier: Modifier,
) {
    val weightColor = CremaTheme.telemetry.weight
    val flowColor = CremaTheme.telemetry.flow
    val planColor = plannedColor()
    val bandColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.04f)
    val boundColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.16f)
    val gridColor = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.08f)
    Canvas(modifier) {
        val samples = series.samples
        if (samples.size < 2) return@Canvas
        val endMs = samples.last().elapsedMs
        val span = max(1L, endMs).toFloat()
        val stairs = plannedStaircase(series.stageMarks, endMs)
        // Keep the planned line in view (with headroom) even on a short pour.
        val planMax = maxPlannedTarget(series.stageMarks) * 1.04f
        val maxW = max(50f, maxOf(samples.maxOf { it.weightG }, planMax))
        val maxF = max(4f, samples.mapNotNull { it.flowGS }.maxOrNull() ?: 0f)
        val inset = 8.dp.toPx()
        val plotW = (size.width - inset * 2f).coerceAtLeast(1f)
        val plotH = (size.height - inset * 2f).coerceAtLeast(1f)
        fun x(t: Long) = inset + (t / span).coerceIn(0f, 1f) * plotW
        fun yW(w: Float) = inset + (1f - (w / maxW).coerceIn(0f, 1f)) * plotH
        // Alternating stage bands + dashed boundaries.
        val marks = series.stageMarks.sortedBy { it.elapsedMs }
        marks.forEachIndexed { i, m ->
            val from = x(m.elapsedMs)
            val to = if (i + 1 < marks.size) x(marks[i + 1].elapsedMs) else inset + plotW
            if (i % 2 == 1) {
                drawRect(
                    bandColor,
                    topLeft = androidx.compose.ui.geometry.Offset(from, inset),
                    size = androidx.compose.ui.geometry.Size((to - from).coerceAtLeast(0f), plotH),
                )
            }
            if (m.elapsedMs > 0) {
                drawLine(
                    boundColor,
                    start = androidx.compose.ui.geometry.Offset(from, inset),
                    end = androidx.compose.ui.geometry.Offset(from, inset + plotH),
                    strokeWidth = 1f,
                    pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 6f)),
                )
            }
        }
        // Horizontal weight gridlines at 50% and 100%.
        listOf(0.5f, 1f).forEach { frac ->
            val y = inset + (1f - frac) * plotH
            drawLine(gridColor, androidx.compose.ui.geometry.Offset(inset, y), androidx.compose.ui.geometry.Offset(inset + plotW, y), 1f)
        }
        // Planned water: the dashed staircase, under the weight curve.
        if (stairs.isNotEmpty()) {
            val path = Path()
            stairs.forEachIndexed { i, s ->
                val y = yW(s.targetG)
                if (i > 0 && stairs[i - 1].t1Ms == s.t0Ms) path.lineTo(x(s.t0Ms), y) else path.moveTo(x(s.t0Ms), y)
                path.lineTo(x(s.t1Ms), y)
            }
            drawPath(
                path,
                planColor,
                style = Stroke(
                    width = 1.4.dp.toPx(),
                    pathEffect = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 4.dp.toPx())),
                ),
            )
        }
        // Pour rate (secondary) beneath the weight curve.
        run {
            val path = Path()
            var started = false
            samples.forEach { s ->
                val f = s.flowGS ?: return@forEach
                val px = x(s.elapsedMs)
                val py = inset + (1f - (f / maxF).coerceIn(0f, 1f)) * plotH
                if (!started) { path.moveTo(px, py); started = true } else path.lineTo(px, py)
            }
            if (started) drawPath(path, flowColor.copy(alpha = 0.75f), style = Stroke(width = 1.2.dp.toPx()))
        }
        run {
            val path = Path()
            samples.forEachIndexed { i, s ->
                val px = x(s.elapsedMs)
                val py = yW(s.weightG)
                if (i == 0) path.moveTo(px, py) else path.lineTo(px, py)
            }
            drawPath(path, weightColor, style = Stroke(width = 2.dp.toPx()))
        }
    }
}

/**
 * The Log-brew form's "Bean" field (issue #10): a pill with the chosen bag and its grams left, opening the
 * [BeanPickerDialog], plus the quiet "more than the N g left in this bag" note
 * when [doseG] exceeds the chosen bag. Picking never changes the app's active
 * bag. [onPick] gets a bean id or [BrewBeanRules.NO_BEAN]. [allowArchived]
 * false keeps archived bags out of the picker.
 */
@Composable
fun BeanPickField(
    beans: List<Bean>,
    roasters: List<Roaster>,
    selectedId: String?,
    doseG: Double,
    onPick: (String) -> Unit,
    modifier: Modifier = Modifier,
    allowArchived: Boolean = true,
    below: @Composable () -> Unit = {},
) {
    val bean = selectedId?.let { id -> beans.firstOrNull { it.id == id } }
    var picking by rememberSaveable { mutableStateOf(false) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Eyebrow("Bean")
        CremaSplitPill(
            icon = "coffee-bean",
            // Bag + grams left (the roaster is in the picker), so the grams
            // never wrap out of a phone-width pill.
            label = bean?.let { b -> b.name + b.remaining?.let { " · ${it.toInt()} g left" }.orEmpty() } ?: NO_BEAN_LABEL,
            onClick = { picking = true },
            modifier = Modifier.testTag("bean-pick"),
        )
        below()
        if (bean != null && BrewBeanRules.overdraws(bean, doseG)) {
            BeanOverdrawNote(BrewBeanRules.overdrawNote(bean))
        }
    }
    if (picking) {
        BeanPickerDialog(
            beans = beans,
            roasters = roasters,
            currentBeanId = selectedId,
            onSelect = { id -> onPick(id ?: BrewBeanRules.NO_BEAN); picking = false },
            onDismiss = { picking = false },
            noBeanLabel = NO_BEAN_LABEL,
            allowArchived = allowArchived,
        )
    }
}

private const val NO_BEAN_LABEL = "No bean — inventory untouched"

/** The quiet warning note — the web log form's `.bl-warn` (warning ink on a faint well). */
@Composable
private fun BeanOverdrawNote(text: String) {
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    val ink = if (dark) Color(0xFFDBA764) else Color(0xFFC7873B)
    Text(
        text,
        style = MaterialTheme.typography.bodySmall.copy(fontSize = 11.5.sp),
        color = ink,
        modifier = Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.04f), RoundedCornerShape(6.dp))
            .border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = 0.06f), RoundedCornerShape(6.dp))
            .padding(horizontal = 10.dp, vertical = 7.dp)
            .testTag("bean-overdraw"),
    )
}
