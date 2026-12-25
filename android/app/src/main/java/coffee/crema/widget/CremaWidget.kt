package coffee.crema.widget

import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.widget.RemoteViews
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.Image
import androidx.glance.ImageProvider
import androidx.glance.LocalContext
import androidx.glance.LocalSize
import androidx.glance.action.Action
import androidx.glance.action.clickable
import androidx.glance.appwidget.AndroidRemoteViews
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.LinearProgressIndicator
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionSendBroadcast
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.appWidgetBackground
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.background
import androidx.glance.color.ColorProvider
import androidx.glance.layout.Alignment
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.size
import androidx.glance.layout.width
import androidx.glance.layout.wrapContentHeight
import androidx.glance.semantics.contentDescription
import androidx.glance.semantics.semantics
import androidx.glance.text.FontFamily
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import coffee.crema.MachineNotices
import coffee.crema.R
import coffee.crema.core.WidgetAction
import coffee.crema.core.WidgetButton
import coffee.crema.core.WidgetPanel
import coffee.crema.core.WidgetTone
import coffee.crema.core.WidgetView
import coffee.crema.ui.MainActivity
import coffee.crema.ui.theme.CremaDarkColors
import coffee.crema.ui.theme.CremaLightColors
import coffee.crema.ui.theme.TelemetryPalette
import androidx.glance.unit.ColorProvider as GlanceColor

/**
 * The home-screen widget (#824, planning/specs/android-widget.md): the
 * core's [WidgetView] in Crema's own colours, at 2×1, 2×2 and 4×2. It only
 * draws; [WidgetStore] holds what. A tap opens Crema, or is a Wake or Sleep
 * for [WidgetPowerReceiver].
 */
class CremaWidget : GlanceAppWidget() {
    override val sizeMode = SizeMode.Responsive(setOf(SMALL, MEDIUM, LARGE, MEDIUM.tall(), LARGE.tall()))

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        WidgetStore.prepare(context)
        provideContent {
            val drawing by WidgetStore.drawing.collectAsState()
            WidgetContent(drawing)
        }
    }

    companion object {
        val SMALL = DpSize(110.dp, 48.dp)
        val MEDIUM = DpSize(110.dp, 116.dp)
        val LARGE = DpSize(250.dp, 116.dp)

        /** From this height there is room for buttons under the words. */
        val BUTTONS_HEIGHT = 150.dp

        fun DpSize.tall() = DpSize(width, BUTTONS_HEIGHT)
    }
}

/** Crema's colours by role, light and dark: the app's theme setting, or the system's. */
private class WidgetColors(private val theme: String) {
    fun of(light: Color, dark: Color): GlanceColor = when (theme) {
        "light" -> ColorProvider(day = light, night = light)
        "dark" -> ColorProvider(day = dark, night = dark)
        else -> ColorProvider(day = light, night = dark)
    }

    val surface = of(CremaLightColors.surfaceContainer, CremaDarkColors.surfaceContainer)
    val text = of(CremaLightColors.onSurface, CremaDarkColors.onSurface)
    val quiet = of(CremaLightColors.onSurfaceVariant, CremaDarkColors.onSurfaceVariant)
    val accent = of(CremaLightColors.primary, CremaDarkColors.primary)
    val onAccent = of(CremaLightColors.onPrimary, CremaDarkColors.onPrimary)
    val button = of(CremaLightColors.surfaceContainerHighest, CremaDarkColors.surfaceContainerHighest)
    val track = of(CremaLightColors.surfaceContainerHighest, CremaDarkColors.surfaceBright)
    val amount = of(WeightOnPaper, TelemetryPalette.Weight)

    fun tone(tone: WidgetTone): GlanceColor = when (tone) {
        WidgetTone.Normal -> text
        WidgetTone.Good -> of(TelemetryPalette.SuccessLight, GoodOnDark)
        WidgetTone.Warm -> of(CremaLightColors.primary, WarmOnDark)
        WidgetTone.Warning -> of(CremaLightColors.error, CremaDarkColors.error)
        WidgetTone.Muted -> quiet
    }
}

// The palette's own hues, lightened or darkened to read as small text (the mockups' values).
private val GoodOnDark = Color(0xFF7AAD7E)
private val WarmOnDark = Color(0xFFDBA764)
private val WeightOnPaper = Color(0xFF8A5510)

@Composable
internal fun WidgetContent(drawing: WidgetDrawing) {
    val view = drawing.view
    val colors = WidgetColors(drawing.theme)
    val size = LocalSize.current
    val open = act(view.tap, drawing.shotId)
    val card = GlanceModifier.fillMaxSize().appWidgetBackground().background(colors.surface)
        .cornerRadius(android.R.dimen.system_app_widget_background_radius).clickable(open)
    if (size.height < CremaWidget.MEDIUM.height) {
        Row(card.padding(horizontal = 14.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(GlanceModifier.defaultWeight()) { Small(view, view.small, colors) }
            view.small.buttons.forEach { Pill(it, colors, act(it.action, drawing.shotId), slim = true) }
        }
    } else {
        val large = size.width >= CremaWidget.LARGE.width
        val whole = if (large) view.large else view.medium
        // On a launcher with low cells the words of a full panel stay; the card's own tap opens Crema.
        val full = whole.name.isNotEmpty() || whole.value.isNotEmpty()
        val panel = if (full && size.height < CremaWidget.BUTTONS_HEIGHT) whole.copy(buttons = emptyList()) else whole
        Column(card.padding(horizontal = 14.dp, vertical = 12.dp)) {
            Panel(view, panel, large, colors, drawing.shotId)
        }
    }
}

@Composable
private fun Small(view: WidgetView, panel: WidgetPanel, colors: WidgetColors) {
    val tone = colors.tone(view.tone)
    // The state is said first, so the eyebrow leads.
    if (panel.eyebrow.isNotEmpty()) Eyebrow(panel.eyebrow, colors.quiet)
    if (panel.title.isNotEmpty()) Words(panel.title, tone, 15.sp, weight = FontWeight.Medium, lines = 2)
    if (panel.timer || panel.amount.isNotEmpty()) {
        Row(verticalAlignment = Alignment.Bottom) { Running(view, panel, colors, 20.sp, 14.sp) }
    }
    Lines(panel, colors)
    if (panel.bar) {
        Spacer(GlanceModifier.height(4.dp))
        Bar(view, tone, colors)
    }
}

@Composable
private fun androidx.glance.layout.ColumnScope.Panel(view: WidgetView, panel: WidgetPanel, large: Boolean, colors: WidgetColors, shotId: String?) {
    val tone = colors.tone(view.tone)
    val headed = panel.eyebrow.isNotEmpty()
    Row(GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        if (headed) Eyebrow(panel.eyebrow, if (view.tone == WidgetTone.Normal) colors.quiet else tone)
        else Words(panel.title, tone, 15.sp, weight = FontWeight.Medium, lines = 2)
        if (panel.corner.isNotEmpty()) {
            Spacer(GlanceModifier.defaultWeight())
            Words(panel.corner, colors.quiet, 11.sp, FontFamily.Monospace)
        }
    }
    if (headed && panel.title.isNotEmpty()) Words(panel.title, tone, 15.sp, weight = FontWeight.Medium, lines = 2)
    if (panel.name.isNotEmpty()) Words(panel.name, colors.text, 19.sp, FontFamily.Serif)
    if (panel.value.isNotEmpty()) {
        // Two weights and an arrow are longer than a time.
        val value = if (panel.value.length <= 6) 28.sp else if (large) 20.sp else 16.sp
        Row(verticalAlignment = Alignment.Bottom) {
            Words(panel.value, colors.text, value, FontFamily.Monospace)
            if (panel.unit.isNotEmpty()) Words(" ${panel.unit}", if (view.tone == WidgetTone.Normal) colors.quiet else tone, 13.sp)
        }
    }
    if (panel.timer || panel.amount.isNotEmpty() || panel.amountUnit.isNotEmpty()) {
        if (large) {
            Row(verticalAlignment = Alignment.Bottom) { Running(view, panel, colors, 26.sp, 17.sp) }
        } else {
            // Side by side they don't fit two cells.
            view.startedAtMs?.takeIf { panel.timer }?.let { Clock(it, colors, 24.sp) }
            Row(verticalAlignment = Alignment.Bottom) { Amount(panel, colors, 15.sp) }
        }
    }
    if (panel.bar) {
        Spacer(GlanceModifier.height(4.dp))
        Bar(view, if (panel.timer) colors.amount else tone, colors)
        Spacer(GlanceModifier.height(4.dp))
    }
    Lines(panel, colors)
    if (panel.buttons.isNotEmpty()) {
        Spacer(GlanceModifier.defaultWeight())
        Row {
            panel.buttons.forEachIndexed { i, button ->
                if (i > 0) Spacer(GlanceModifier.width(8.dp))
                Pill(button, colors, act(button.action, shotId))
            }
        }
    }
}

/** One line alone, a reason say, may wrap. */
@Composable
private fun Lines(panel: WidgetPanel, colors: WidgetColors) {
    val most = if (panel.lines.size == 1) 2 else 1
    panel.lines.forEach { Words(it, colors.quiet, 11.sp, FontFamily.Monospace, lines = most) }
}

/** The running clock and the amount beside it. */
@Composable
private fun Running(view: WidgetView, panel: WidgetPanel, colors: WidgetColors, clock: TextUnit, amount: TextUnit) {
    view.startedAtMs?.takeIf { panel.timer }?.let { started ->
        Clock(started, colors, clock)
        Spacer(GlanceModifier.width(10.dp))
    }
    Amount(panel, colors, amount)
}

@Composable
private fun Amount(panel: WidgetPanel, colors: WidgetColors, amount: TextUnit) {
    if (panel.amount.isNotEmpty()) Words(panel.amount, colors.amount, amount, FontFamily.Monospace)
    if (panel.amountUnit.isNotEmpty()) Words(" ${panel.amountUnit}", colors.quiet, 11.sp, FontFamily.Monospace)
}

/** A clock the launcher ticks itself, from [startedAtMs]. */
@Composable
private fun Clock(startedAtMs: Long, colors: WidgetColors, size: TextUnit) {
    val context = LocalContext.current
    val views = RemoteViews(context.packageName, R.layout.widget_clock).apply {
        val base = SystemClock.elapsedRealtime() - (System.currentTimeMillis() - startedAtMs)
        setChronometer(R.id.widget_clock, base, null, true)
        setTextViewTextSize(R.id.widget_clock, android.util.TypedValue.COMPLEX_UNIT_SP, size.value)
        setTextColor(R.id.widget_clock, colors.text.getColor(context).toArgb())
    }
    AndroidRemoteViews(views, GlanceModifier.wrapContentHeight())
}

@Composable
private fun Bar(view: WidgetView, color: GlanceColor, colors: WidgetColors) {
    LinearProgressIndicator(
        progress = view.progress ?: 0f,
        modifier = GlanceModifier.fillMaxWidth().height(4.dp),
        color = color,
        backgroundColor = colors.track,
    )
}

@Composable
private fun Eyebrow(text: String, color: GlanceColor) = Words(text, color, 11.sp, weight = FontWeight.Bold)

@Composable
private fun Words(text: String, color: GlanceColor, size: TextUnit, family: FontFamily? = null, weight: FontWeight? = null, lines: Int = 1) {
    Text(text, maxLines = lines, style = TextStyle(color = color, fontSize = size, fontFamily = family, fontWeight = weight))
}

@Composable
private fun Pill(button: WidgetButton, colors: WidgetColors, action: Action, slim: Boolean = false) {
    Box(
        GlanceModifier.semantics { contentDescription = button.description.ifEmpty { button.label } }.height(40.dp).background(if (button.primary) colors.accent else colors.button)
            .cornerRadius(20.dp).padding(horizontal = if (slim) 12.dp else 16.dp).clickable(action),
        contentAlignment = Alignment.Center,
    ) {
        Words(button.label, if (button.primary) colors.onAccent else colors.text, 13.sp, weight = FontWeight.Medium)
    }
}

/** Wake and Sleep go to the receiver; the rest open Crema where [action] says. */
@Composable
private fun act(action: WidgetAction, shotId: String?): Action {
    val context = LocalContext.current
    return powerIntent(context, action)?.let { actionSendBroadcast(it) } ?: actionStartActivity(openIntent(context, action, shotId))
}

internal fun powerIntent(context: Context, action: WidgetAction): Intent? = when (action) {
    WidgetAction.Wake -> WidgetPowerReceiver.ACTION_WAKE
    WidgetAction.Sleep -> WidgetPowerReceiver.ACTION_SLEEP
    else -> null
}?.let { Intent(context, WidgetPowerReceiver::class.java).setAction(it) }

/** The identifier keeps the taps' pending intents apart. */

internal fun openIntent(context: Context, action: WidgetAction, shotId: String?): Intent {
    val intent = Intent(context, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    return when {
        action == WidgetAction.RateShot && shotId != null -> intent.putExtra(MachineNotices.EXTRA_OPEN_SHOT, shotId).setIdentifier("widget-$shotId")
        action == WidgetAction.OpenBrew -> intent.putExtra(MachineNotices.EXTRA_OPEN_PAGE, "brew").setIdentifier("widget-brew")
        else -> intent.putExtra(MachineNotices.EXTRA_OPEN_PAGE, "history").setIdentifier("widget-history")
    }
}
