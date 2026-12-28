package coffee.crema.ui.components

import coffee.crema.ui.fmt
import coffee.crema.core.ConfirmAction
import coffee.crema.core.ConfirmGate
import coffee.crema.core.ConfirmLevel
import coffee.crema.ui.GrinderDot
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import coffee.crema.history.localDateOf
import coffee.crema.history.localTimeOf
import coffee.crema.history.withLocalDate
import coffee.crema.history.withLocalTime
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.foundation.Canvas
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.em
import androidx.compose.ui.text.TextStyle
import coffee.crema.ui.theme.Newsreader
import coffee.crema.ui.theme.HankenGrotesk
import coffee.crema.ui.theme.JetBrainsMono
import androidx.compose.ui.res.painterResource
import coffee.crema.R
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.TelemetrySample
import com.adamglin.PhosphorIcons
import com.adamglin.phosphoricons.Regular
import com.adamglin.phosphoricons.regular.ArrowCounterClockwise
import com.adamglin.phosphoricons.regular.CloudSun
import com.adamglin.phosphoricons.regular.CloudMoon
import com.adamglin.phosphoricons.regular.CloudFog
import com.adamglin.phosphoricons.regular.CloudRain
import com.adamglin.phosphoricons.regular.CloudSnow
import com.adamglin.phosphoricons.regular.CloudLightning
import com.adamglin.phosphoricons.regular.LockKey
import com.adamglin.phosphoricons.regular.Flame
import com.adamglin.phosphoricons.regular.ArrowDown
import com.adamglin.phosphoricons.regular.ArrowLeft
import com.adamglin.phosphoricons.regular.ArrowUp
import com.adamglin.phosphoricons.regular.Bluetooth
import com.adamglin.phosphoricons.regular.Bug
import com.adamglin.phosphoricons.regular.Calendar
import com.adamglin.phosphoricons.regular.ChatsCircle
import com.adamglin.phosphoricons.regular.Cube
import com.adamglin.phosphoricons.regular.House
import com.adamglin.phosphoricons.regular.Link
import com.adamglin.phosphoricons.regular.PlugsConnected
import com.adamglin.phosphoricons.regular.SignIn
import com.adamglin.phosphoricons.regular.SignOut
import com.adamglin.phosphoricons.regular.Warning
import com.adamglin.phosphoricons.regular.Cloud
import com.adamglin.phosphoricons.regular.ClockCounterClockwise
import com.adamglin.phosphoricons.regular.CloudArrowDown
import com.adamglin.phosphoricons.regular.CloudArrowUp
import com.adamglin.phosphoricons.regular.CloudCheck
import com.adamglin.phosphoricons.regular.Check
import com.adamglin.phosphoricons.regular.Clock
import com.adamglin.phosphoricons.regular.Fire
import com.adamglin.phosphoricons.regular.Leaf
import com.adamglin.phosphoricons.regular.Package
import com.adamglin.phosphoricons.regular.SortAscending
import com.adamglin.phosphoricons.regular.Coffee
import com.adamglin.phosphoricons.regular.Copy
import com.adamglin.phosphoricons.regular.GearSix
import com.adamglin.phosphoricons.regular.LinkBreak
import com.adamglin.phosphoricons.regular.Minus
import com.adamglin.phosphoricons.regular.MinusCircle
import com.adamglin.phosphoricons.regular.PencilSimple
import com.adamglin.phosphoricons.regular.Plus
import com.adamglin.phosphoricons.regular.Power
import com.adamglin.phosphoricons.regular.Question
import com.adamglin.phosphoricons.regular.SlidersHorizontal
import com.adamglin.phosphoricons.regular.SpeakerHigh
import com.adamglin.phosphoricons.regular.Timer
import com.adamglin.phosphoricons.regular.Trash
import com.adamglin.phosphoricons.regular.X
import com.adamglin.phosphoricons.regular.Bell
import com.adamglin.phosphoricons.regular.BellSlash
import com.adamglin.phosphoricons.regular.CaretDown
import com.adamglin.phosphoricons.regular.CaretRight
import com.adamglin.phosphoricons.regular.CheckCircle
import com.adamglin.phosphoricons.regular.DotsThreeVertical
import com.adamglin.phosphoricons.regular.Export
import com.adamglin.phosphoricons.regular.MagnifyingGlass
import com.adamglin.phosphoricons.regular.Shapes
import com.adamglin.phosphoricons.regular.Shuffle
import com.adamglin.phosphoricons.regular.Star
import com.adamglin.phosphoricons.Fill
import com.adamglin.phosphoricons.fill.Moon
import com.adamglin.phosphoricons.fill.Plugs
import com.adamglin.phosphoricons.fill.Sun
import com.adamglin.phosphoricons.fill.Star as StarFilled
import com.adamglin.phosphoricons.fill.PushPin as PushPinFilled
import com.adamglin.phosphoricons.regular.PushPin
import com.adamglin.phosphoricons.fill.Scales as ScalesFilled
import com.adamglin.phosphoricons.fill.ListBullets as ListBulletsFilled
import com.adamglin.phosphoricons.fill.CoffeeBean as CoffeeBeanFilled
import com.adamglin.phosphoricons.fill.ChartLine as ChartLineFilled
import com.adamglin.phosphoricons.regular.ArrowLineDown
import com.adamglin.phosphoricons.regular.BookOpen
import com.adamglin.phosphoricons.regular.CookingPot
import com.adamglin.phosphoricons.regular.Plant
import com.adamglin.phosphoricons.regular.MagnifyingGlassPlus
import com.adamglin.phosphoricons.regular.Prohibit
import com.adamglin.phosphoricons.regular.Tag
import com.adamglin.phosphoricons.regular.ArrowRight
import com.adamglin.phosphoricons.regular.BluetoothConnected
import com.adamglin.phosphoricons.regular.BluetoothSlash
import com.adamglin.phosphoricons.regular.CalendarBlank
import com.adamglin.phosphoricons.regular.Camera
import com.adamglin.phosphoricons.regular.Image
import com.adamglin.phosphoricons.regular.CircleHalf
import com.adamglin.phosphoricons.regular.DeviceMobile
import com.adamglin.phosphoricons.regular.Devices
import com.adamglin.phosphoricons.regular.FloppyDisk
import com.adamglin.phosphoricons.regular.List
import com.adamglin.phosphoricons.regular.WifiHigh
import com.adamglin.phosphoricons.Duotone
import com.adamglin.phosphoricons.duotone.FileText
import com.adamglin.phosphoricons.duotone.FileZip
import com.adamglin.phosphoricons.duotone.FileCode
import com.adamglin.phosphoricons.regular.UploadSimple
import com.adamglin.phosphoricons.regular.ListBullets
import com.adamglin.phosphoricons.regular.Lock
import com.adamglin.phosphoricons.regular.CoffeeBean
import com.adamglin.phosphoricons.regular.ChartLine
import com.adamglin.phosphoricons.regular.Scales
import com.adamglin.phosphoricons.regular.BookmarkSimple
import com.adamglin.phosphoricons.regular.Gauge
import com.adamglin.phosphoricons.regular.Drop
import com.adamglin.phosphoricons.regular.DropHalf
import com.adamglin.phosphoricons.regular.Thermometer
import com.adamglin.phosphoricons.regular.ShareNetwork
import com.adamglin.phosphoricons.regular.Wrench
import com.adamglin.phosphoricons.regular.Info
import com.adamglin.phosphoricons.regular.Snowflake
import com.adamglin.phosphoricons.regular.Archive
import com.adamglin.phosphoricons.regular.Storefront
import com.adamglin.phosphoricons.regular.Monitor
import com.adamglin.phosphoricons.regular.ArrowCircleUp
import com.adamglin.phosphoricons.regular.ArrowSquareOut
import com.adamglin.phosphoricons.regular.ArrowsOut
import com.adamglin.phosphoricons.regular.ArrowsClockwise
import com.adamglin.phosphoricons.regular.ArrowsLeftRight
import com.adamglin.phosphoricons.regular.DownloadSimple
import com.adamglin.phosphoricons.regular.PaperPlaneTilt
import com.adamglin.phosphoricons.regular.Cylinder
import com.adamglin.phosphoricons.regular.Flask
import com.adamglin.phosphoricons.regular.Funnel
import com.adamglin.phosphoricons.regular.FunnelSimple
import com.adamglin.phosphoricons.regular.Hourglass
import com.adamglin.phosphoricons.regular.HourglassSimple
import com.adamglin.phosphoricons.regular.Waves
import com.adamglin.phosphoricons.regular.Jar
import com.adamglin.phosphoricons.regular.Pause
import com.adamglin.phosphoricons.regular.PlusCircle
import com.adamglin.phosphoricons.regular.SkipForward
import com.adamglin.phosphoricons.regular.Sparkle
import com.adamglin.phosphoricons.regular.Wind
import com.adamglin.phosphoricons.regular.Target
import com.adamglin.phosphoricons.regular.Play
import com.adamglin.phosphoricons.regular.Cloud
import com.adamglin.phosphoricons.regular.Stop

/*
 * Crema component library — a faithful port of tablet/m3-components.jsx.
 *
 * These wrap stock Material 3 composables and pin them to Crema conventions so
 * screen code stays declarative. Names mirror the JSX (M3Button → CremaButton,
 * M3SegmentedButton → CremaSegmentedButton, …) so porting screens is mechanical.
 *
 * ICONS: the mockup uses Phosphor (regular weight). Bound via
 *     implementation("com.adamglin:phosphor-icon:1.0.0")
 * in [PhIcon] below — screen code references the exact Phosphor names
 * ("coffee", "gear-six", "bluetooth", "link-break", …).
 */

// ── Icon — Phosphor (regular weight) via com.adamglin:phosphor-icon ──────────
// Screen code references icons by their exact Phosphor kebab-case name; this maps
// each to the library's PascalCase ImageVector accessor. Unknown/typo'd names
// fall back to a question-mark glyph rather than crashing. sizeDp ∈ {16,18,20,24,
// 32} per the icon spec; tint defaults to the current content color.
@Composable
fun PhIcon(
    name: String,
    modifier: Modifier = Modifier,
    tint: Color = LocalContentColor.current,
    sizeDp: Int = 20,
    contentDescription: String? = name,
) {
    Icon(
        // An unknown name is a question mark, never a crash; IconNamesTest finds them.
        imageVector = phIconVector(name) ?: PhosphorIcons.Regular.Question,
        contentDescription = contentDescription,
        modifier = modifier.size(sizeDp.dp),
        tint = tint,
    )
}

/** The glyph [name] draws; null when it isn't in this list. */
internal fun phIconVector(name: String): ImageVector? {
    return when (name) {
        "arrow-counter-clockwise" -> PhosphorIcons.Regular.ArrowCounterClockwise
        "arrow-down" -> PhosphorIcons.Regular.ArrowDown
        "arrow-left" -> PhosphorIcons.Regular.ArrowLeft
        "arrow-up" -> PhosphorIcons.Regular.ArrowUp
        "bluetooth" -> PhosphorIcons.Regular.Bluetooth
        "bug" -> PhosphorIcons.Regular.Bug
        "calendar" -> PhosphorIcons.Regular.Calendar
        "chats-circle" -> PhosphorIcons.Regular.ChatsCircle
        "clock-counter-clockwise" -> PhosphorIcons.Regular.ClockCounterClockwise
        "cloud" -> PhosphorIcons.Regular.Cloud
        "cloud-arrow-down" -> PhosphorIcons.Regular.CloudArrowDown
        "cloud-arrow-up" -> PhosphorIcons.Regular.CloudArrowUp
        "cloud-check" -> PhosphorIcons.Regular.CloudCheck
        "cloud-sun" -> PhosphorIcons.Regular.CloudSun
        "cloud-moon" -> PhosphorIcons.Regular.CloudMoon
        "cloud-fog" -> PhosphorIcons.Regular.CloudFog
        "cloud-rain" -> PhosphorIcons.Regular.CloudRain
        "cloud-snow" -> PhosphorIcons.Regular.CloudSnow
        "cloud-lightning" -> PhosphorIcons.Regular.CloudLightning
        "check" -> PhosphorIcons.Regular.Check
        "cube" -> PhosphorIcons.Regular.Cube
        "house" -> PhosphorIcons.Regular.House
        "link" -> PhosphorIcons.Regular.Link
        "lock-key" -> PhosphorIcons.Regular.LockKey
        "plugs-connected" -> PhosphorIcons.Regular.PlugsConnected
        "sign-in" -> PhosphorIcons.Regular.SignIn
        "sign-out" -> PhosphorIcons.Regular.SignOut
        "clock" -> PhosphorIcons.Regular.Clock
        "fire" -> PhosphorIcons.Regular.Fire
        "flame" -> PhosphorIcons.Regular.Flame
        "leaf" -> PhosphorIcons.Regular.Leaf
        "package" -> PhosphorIcons.Regular.Package
        "sort-ascending" -> PhosphorIcons.Regular.SortAscending
        "coffee" -> PhosphorIcons.Regular.Coffee
        "copy" -> PhosphorIcons.Regular.Copy
        "gear-six" -> PhosphorIcons.Regular.GearSix
        "link-break" -> PhosphorIcons.Regular.LinkBreak
        "minus" -> PhosphorIcons.Regular.Minus
        "minus-circle" -> PhosphorIcons.Regular.MinusCircle
        "pencil-simple" -> PhosphorIcons.Regular.PencilSimple
        "plus" -> PhosphorIcons.Regular.Plus
        "power" -> PhosphorIcons.Regular.Power
        "file-text" -> PhosphorIcons.Duotone.FileText
        "file-zip" -> PhosphorIcons.Duotone.FileZip
        "file-code" -> PhosphorIcons.Duotone.FileCode
        "plugs" -> PhosphorIcons.Fill.Plugs
        "moon" -> PhosphorIcons.Fill.Moon
        "sun" -> PhosphorIcons.Fill.Sun
        "sliders-horizontal" -> PhosphorIcons.Regular.SlidersHorizontal
        "speaker-high" -> PhosphorIcons.Regular.SpeakerHigh
        "timer" -> PhosphorIcons.Regular.Timer
        "trash" -> PhosphorIcons.Regular.Trash
        "x" -> PhosphorIcons.Regular.X
        "bell" -> PhosphorIcons.Regular.Bell
        "bell-slash" -> PhosphorIcons.Regular.BellSlash
        "caret-down" -> PhosphorIcons.Regular.CaretDown
        "caret-right" -> PhosphorIcons.Regular.CaretRight
        "check-circle" -> PhosphorIcons.Regular.CheckCircle
        "dots-three-vertical" -> PhosphorIcons.Regular.DotsThreeVertical
        "export" -> PhosphorIcons.Regular.Export
        "magnifying-glass" -> PhosphorIcons.Regular.MagnifyingGlass
        "shapes" -> PhosphorIcons.Regular.Shapes
        "shuffle" -> PhosphorIcons.Regular.Shuffle
        "star" -> PhosphorIcons.Regular.Star
        "star-fill" -> PhosphorIcons.Fill.StarFilled
        "push-pin" -> PhosphorIcons.Regular.PushPin
        "push-pin-fill" -> PhosphorIcons.Fill.PushPinFilled
        "upload-simple" -> PhosphorIcons.Regular.UploadSimple
        "list-bullets" -> PhosphorIcons.Regular.ListBullets
        "coffee-bean" -> PhosphorIcons.Regular.CoffeeBean
        "chart-line" -> PhosphorIcons.Regular.ChartLine
        "scales" -> PhosphorIcons.Regular.Scales
        "bookmark-simple" -> PhosphorIcons.Regular.BookmarkSimple
        "gauge" -> PhosphorIcons.Regular.Gauge
        "drop" -> PhosphorIcons.Regular.Drop
        "drop-half" -> PhosphorIcons.Regular.DropHalf
        "thermometer" -> PhosphorIcons.Regular.Thermometer
        "lock" -> PhosphorIcons.Regular.Lock
        "share-network" -> PhosphorIcons.Regular.ShareNetwork
        "warning" -> PhosphorIcons.Regular.Warning
        "wrench" -> PhosphorIcons.Regular.Wrench
        "info" -> PhosphorIcons.Regular.Info
        "snowflake" -> PhosphorIcons.Regular.Snowflake
        "archive" -> PhosphorIcons.Regular.Archive
        "storefront" -> PhosphorIcons.Regular.Storefront
        "monitor" -> PhosphorIcons.Regular.Monitor
        "arrow-circle-up" -> PhosphorIcons.Regular.ArrowCircleUp
        "arrow-square-out" -> PhosphorIcons.Regular.ArrowSquareOut
        "arrows-clockwise" -> PhosphorIcons.Regular.ArrowsClockwise
        "arrows-left-right" -> PhosphorIcons.Regular.ArrowsLeftRight
        "arrows-out" -> PhosphorIcons.Regular.ArrowsOut
        "download-simple" -> PhosphorIcons.Regular.DownloadSimple
        "paper-plane-tilt" -> PhosphorIcons.Regular.PaperPlaneTilt
        "funnel" -> PhosphorIcons.Regular.Funnel
        // Brew Log method marks (issue #10) — one glyph per method,
        // shared with the web MethodMark mapping.
        "funnel-simple" -> PhosphorIcons.Regular.FunnelSimple
        "cylinder" -> PhosphorIcons.Regular.Cylinder
        "jar" -> PhosphorIcons.Regular.Jar
        "hourglass" -> PhosphorIcons.Regular.Hourglass
        "flask" -> PhosphorIcons.Regular.Flask
        "hourglass-simple" -> PhosphorIcons.Regular.HourglassSimple
        "waves" -> PhosphorIcons.Regular.Waves
        "pause" -> PhosphorIcons.Regular.Pause
        "skip-forward" -> PhosphorIcons.Regular.SkipForward
        "plus-circle" -> PhosphorIcons.Regular.PlusCircle
        "sparkle" -> PhosphorIcons.Regular.Sparkle
        "wind" -> PhosphorIcons.Regular.Wind
        "target" -> PhosphorIcons.Regular.Target
        "play" -> PhosphorIcons.Regular.Play
        "stop" -> PhosphorIcons.Regular.Stop
        // Phone (handset) chrome + screens.
        "scales-fill" -> PhosphorIcons.Fill.ScalesFilled
        "list-bullets-fill" -> PhosphorIcons.Fill.ListBulletsFilled
        "coffee-bean-fill" -> PhosphorIcons.Fill.CoffeeBeanFilled
        "chart-line-fill" -> PhosphorIcons.Fill.ChartLineFilled
        "arrow-line-down" -> PhosphorIcons.Regular.ArrowLineDown
        "book-open" -> PhosphorIcons.Regular.BookOpen
        "cooking-pot" -> PhosphorIcons.Regular.CookingPot
        "plant" -> PhosphorIcons.Regular.Plant
        "arrow-right" -> PhosphorIcons.Regular.ArrowRight
        "bluetooth-connected" -> PhosphorIcons.Regular.BluetoothConnected
        "bluetooth-slash" -> PhosphorIcons.Regular.BluetoothSlash
        "calendar-blank" -> PhosphorIcons.Regular.CalendarBlank
        "camera" -> PhosphorIcons.Regular.Camera
        "circle-half" -> PhosphorIcons.Regular.CircleHalf
        "device-mobile" -> PhosphorIcons.Regular.DeviceMobile
        "devices" -> PhosphorIcons.Regular.Devices
        "floppy-disk" -> PhosphorIcons.Regular.FloppyDisk
        "image" -> PhosphorIcons.Regular.Image
        "list" -> PhosphorIcons.Regular.List
        "wifi-high" -> PhosphorIcons.Regular.WifiHigh
        "archive-box" -> PhosphorIcons.Regular.Package
        "magnifying-glass-plus" -> PhosphorIcons.Regular.MagnifyingGlassPlus
        "prohibit" -> PhosphorIcons.Regular.Prohibit
        "question" -> PhosphorIcons.Regular.Question
        "tag" -> PhosphorIcons.Regular.Tag
        else -> null
    }
}

/**
 * The one 5-star rating row (issue 36) — was hand-rolled at ~8 sites across both
 * shells with byte-divergent sizes/tints. `onChange == null` is the read-only
 * variant (plain stars, no touch target); otherwise each star gets a circular
 * [touchDp] tap area and tapping the current value clears to 0 (the editors'
 * shared behaviour). `starDp`/[emptyTint] are configurable so a compact inline
 * row (history list, bean card) and a full editor control share one impl.
 */
@Composable
fun CremaStarRating(
    value: Int,
    modifier: Modifier = Modifier,
    onChange: ((Int) -> Unit)? = null,
    starDp: Int = 22,
    touchDp: Int = 40,
    spacingDp: Int = if (onChange != null) 2 else 1,
    filledTint: Color = MaterialTheme.colorScheme.primary,
    emptyTint: Color = MaterialTheme.colorScheme.onSurfaceVariant,
    max: Int = 5,
) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(spacingDp.dp)) {
        (1..max).forEach { n ->
            val icon = if (n <= value) "star-fill" else "star"
            val tint = if (n <= value) filledTint else emptyTint
            if (onChange != null) {
                Box(
                    Modifier.size(touchDp.dp).clip(CircleShape).clickable { onChange(if (n == value) 0 else n) },
                    contentAlignment = Alignment.Center,
                ) { PhIcon(icon, sizeDp = starDp, tint = tint) }
            } else {
                PhIcon(icon, sizeDp = starDp, tint = tint)
            }
        }
    }
}

/**
 * CremaSparkChart — the tiny multi-channel shot silhouette for history list rows
 * (issue 34, was `SparkChart` on tablet ≡ `PhoneSpark` on phone, byte-identical
 * but for stroke/inset). Web `.hi-row` mini chart: temp + weight + flow behind,
 * pressure on top, each channel min-max normalised to the box on its own scale
 * (preserveAspectRatio: none — both axes stretch to fill). Series with <2 samples
 * draw nothing (the caller still sizes the box so row heights stay uniform).
 * [insetDp] keeps the round caps off the rounded corners; stroke widths are
 * per-channel so the denser phone row can run slightly thinner.
 */
@Composable
fun CremaSparkChart(
    samples: List<TelemetrySample>,
    modifier: Modifier = Modifier,
    insetDp: Float = 2f,
    tempStroke: Float = 1.1f,
    weightStroke: Float = 1.3f,
    flowStroke: Float = 1.3f,
    pressureStroke: Float = 1.8f,
) {
    val tel = CremaTheme.telemetry
    Canvas(modifier) {
        if (samples.size < 2) return@Canvas
        val firstT = samples.first().elapsedMs.toFloat()
        val tSpan = (samples.last().elapsedMs.toFloat() - firstT).takeIf { it > 0f } ?: 1f
        val inset = insetDp.dp.toPx()
        val plotW = (size.width - inset * 2f).coerceAtLeast(1f)
        val plotH = (size.height - inset * 2f).coerceAtLeast(1f)
        fun channel(color: Color, widthDp: Float, value: (TelemetrySample) -> Float?) {
            var mn = Float.POSITIVE_INFINITY
            var mx = Float.NEGATIVE_INFINITY
            samples.forEach { s -> value(s)?.let { v -> if (v < mn) mn = v; if (v > mx) mx = v } }
            val span = (mx - mn).takeIf { it > 0f } ?: return
            val path = Path()
            var started = false
            samples.forEach { s ->
                val v = value(s) ?: return@forEach
                val x = inset + ((s.elapsedMs.toFloat() - firstT) / tSpan) * plotW
                val y = inset + (1f - (v - mn) / span) * plotH
                if (!started) { path.moveTo(x, y); started = true } else path.lineTo(x, y)
            }
            drawPath(path, color = color, style = Stroke(width = widthDp.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
        channel(tel.temp.copy(alpha = 0.75f), tempStroke) { it.headTemp }
        channel(tel.weight.copy(alpha = 0.9f), weightStroke) { it.weight }
        channel(tel.flow.copy(alpha = 0.9f), flowStroke) { it.flow }
        channel(tel.pressure, pressureStroke) { it.pressure }
    }
}

// ── Eyebrow — the small all-caps meta-label above readouts/sections ─────────
// 10.5sp, +0.7 tracking, uppercase, on-surface-variant. Used everywhere.
@Composable
fun Eyebrow(text: String, modifier: Modifier = Modifier, color: Color = MaterialTheme.colorScheme.onSurfaceVariant) {
    Text(
        text = text.uppercase(),
        style = MaterialTheme.typography.labelSmall.copy(fontSize = androidx.compose.ui.unit.TextUnit(10.5f, androidx.compose.ui.unit.TextUnitType.Sp)),
        color = color,
        // Stay on ONE line when horizontally starved (narrow 7" tablet columns):
        // clip the tail rather than wrap into a 1-char-wide vertical column.
        maxLines = 1,
        softWrap = false,
        overflow = TextOverflow.Clip,
        modifier = modifier,
    )
}

/**
 * [Eyebrow] over pre-styled text — the search-highlight path (issue 62).
 * The caller has already cased the runs (via `highlighted(…, transform =
 * UPPERCASE)`), because uppercasing an `AnnotatedString` here would have to
 * re-map every span offset.
 */
@Composable
fun Eyebrow(
    text: androidx.compose.ui.text.AnnotatedString,
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.onSurfaceVariant,
) {
    Text(
        text = text,
        style = MaterialTheme.typography.labelSmall.copy(fontSize = androidx.compose.ui.unit.TextUnit(10.5f, androidx.compose.ui.unit.TextUnitType.Sp)),
        color = color,
        maxLines = 1,
        softWrap = false,
        overflow = TextOverflow.Clip,
        modifier = modifier,
    )
}

// ── Buttons ─────────────────────────────────────────────────────────────────
enum class CremaButtonVariant { Filled, Tonal, Outlined, Text }

@Composable
fun CremaButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    variant: CremaButtonVariant = CremaButtonVariant.Filled,
    icon: String? = null,
    enabled: Boolean = true,
    danger: Boolean = false, // text-button error color (e.g. Disconnect / Delete)
    label: String,
) {
    val content: @Composable RowScope.() -> Unit = {
        if (icon != null) { PhIcon(icon, sizeDp = 18); Spacer(Modifier.width(8.dp)) }
        // One line, ellipsised — a narrow button slot (7" tablet cards) must not
        // wrap "Loaded on Brew" onto a second line and overflow the button.
        Text(label, style = MaterialTheme.typography.labelLarge, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
    }
    // Stock M3 pill shape (no shapes.small override) — the handset design uses
    // full pills everywhere, and the tablet now matches it instead of the PWA's
    // squared 8dp buttons.
    when (variant) {
        CremaButtonVariant.Filled -> Button(onClick, modifier, enabled = enabled, content = content)
        CremaButtonVariant.Tonal -> FilledTonalButton(onClick, modifier, enabled = enabled, content = content)
        CremaButtonVariant.Outlined -> OutlinedButton(onClick, modifier, enabled = enabled, content = content)
        CremaButtonVariant.Text -> TextButton(
            onClick, modifier, enabled = enabled,
            colors = if (danger) ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error) else ButtonDefaults.textButtonColors(),
            content = content,
        )
    }
}

// IconButton — standard 48dp touch target. tone: Standard | Filled | Tonal.
enum class CremaIconTone { Standard, Filled, Tonal }

@Composable
fun CremaIconButton(icon: String, onClick: () -> Unit, modifier: Modifier = Modifier, tone: CremaIconTone = CremaIconTone.Standard, contentDescription: String = icon) {
    when (tone) {
        CremaIconTone.Standard -> IconButton(onClick, modifier) { PhIcon(icon, sizeDp = 24, contentDescription = contentDescription) }
        CremaIconTone.Filled -> FilledIconButton(onClick, modifier) { PhIcon(icon, sizeDp = 24, contentDescription = contentDescription) }
        CremaIconTone.Tonal -> FilledTonalIconButton(onClick, modifier) { PhIcon(icon, sizeDp = 24, contentDescription = contentDescription) }
    }
}

// ── Split button (PWA SplitButton) — a primary action butted against a caret ──
// that opens a format menu: eyebrow head + rows of [duotone icon · title · sub].
data class SplitMenuItem(
    val icon: String,
    val title: String,
    val sub: String,
    val enabled: Boolean = true,
    val onClick: () -> Unit,
)

@Composable
fun CremaSplitButton(
    icon: String,
    label: String,
    menuHead: String,
    items: List<SplitMenuItem>,
    onPrimary: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    var open by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(999.dp)
    // Same hairline as M3's OutlinedButton (outlineVariant) so Import / Export
    // read as one family — the old outline@50% was visibly brighter.
    val border = MaterialTheme.colorScheme.outlineVariant
    // onSurfaceVariant — what the stock OutlinedButton beside it (Import)
    // resolves its label to, so the pair share the same off-white.
    val content = if (enabled) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f)
    Box(modifier) {
        Row(
            // Pin to the M3 button height (40dp) so Export lines up with the
            // OutlinedButton (Import) + filled button (Add) beside it. The halves
            // fill the height, so only horizontal padding shapes them — the old
            // top/bottom-9 padding rendered ~2dp short ("Export is smaller").
            Modifier.clip(shape).border(1.dp, border, shape).height(40.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Primary half.
            Row(
                Modifier
                    .fillMaxHeight()
                    .clickable(enabled = enabled, onClick = onPrimary)
                    .padding(start = 16.dp, end = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                PhIcon(icon, sizeDp = 18, tint = content)
                Text(label, style = MaterialTheme.typography.labelLarge, color = content)
            }
            Box(Modifier.width(1.dp).height(22.dp).background(border))
            // Caret half.
            Box(
                Modifier
                    .fillMaxHeight()
                    .clip(shape)
                    .clickable(enabled = enabled) { open = true }
                    .padding(horizontal = 10.dp),
                contentAlignment = Alignment.Center,
            ) {
                PhIcon("caret-down", sizeDp = 13, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (open) coffee.crema.ui.brewlog.CoversBrew()
        DropdownMenu(
            expanded = open,
            onDismissRequest = { open = false },
            modifier = Modifier.widthIn(min = 288.dp),
        ) {
            Eyebrow(menuHead, Modifier.padding(start = 12.dp, end = 12.dp, top = 6.dp, bottom = 4.dp))
            items.forEach { item ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable(enabled = item.enabled) { item.onClick(); open = false }
                        .padding(horizontal = 12.dp, vertical = 9.dp)
                        .alpha(if (item.enabled) 1f else 0.45f),
                    horizontalArrangement = Arrangement.spacedBy(11.dp),
                    verticalAlignment = Alignment.Top,
                ) {
                    PhIcon(item.icon, sizeDp = 20, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(top = 1.dp))
                    Column(Modifier.weight(1f)) {
                        Text(item.title, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurface)
                        Text(item.sub, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, lineHeight = 15.sp)
                    }
                }
            }
        }
    }
}

// ── Scale pill — flat 48dp neutral action (surfaceContainerHigh), icon + label.
// The design's secondary action on Scale (Reset peak / Start timer); distinct
// from CremaButton's M3 filled/tonal/outlined/text variants.
@Composable
fun ScalePillButton(icon: String, label: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(999.dp), // a real pill — matches the handset chrome
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = modifier.fillMaxWidth().height(48.dp),
    ) {
        Row(Modifier.fillMaxSize(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            PhIcon(icon, sizeDp = 18)
            Spacer(Modifier.width(8.dp))
            Text(label, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurface)
        }
    }
}

// ── Library-card geometry — ONE source of truth for the 3 library screens ────
// Profiles / Beans / History cards each hard-coded the same paddings, radius,
// preview height and grid gaps as inline literals (they matched, but would
// silently drift on any edit — the "cards different sizes" risk). Pull them
// here so the set stays provably identical. Values from the proto's v2 card
// anatomy (screens.css). Reserved head/tag rows keep cards in a grid row
// equal-height regardless of active/pinned/tag content.
object CremaCardSpec {
    val radius = 16.dp            // large corner — tablet tiles
    val phoneRadius = 18.dp       // handset large-surface corner (cards, hero panels, dropdown sheets) — intentionally softer than the 16dp tablet tile
    val pad = 16.dp               // card body padding
    val gap = 12.dp               // inter-row gap inside a card
    val gridGap = 16.dp           // gap between cards
    val previewHeight = 96.dp     // curve/figure preview height
    val headMinHeight = 28.dp     // reserved head row (LOADED pill / pin star)
    val tagRowMinHeight = 22.dp   // reserved tag row (empty != collapsed)
    val gridContentPadding = PaddingValues(top = 8.dp, bottom = 24.dp)
}

// ── Card ────────────────────────────────────────────────────────────────────
// Crema "filled" card: surfaceContainer (one step up from the page). On DARK
// there is NO border and NO bottom shadow — elevation is the lighter surface.
// On LIGHT, M3's tonal elevation + a hairline reads correctly. Header pad
// 20×24, body pad 24 — apply paddings inside `content`.
@Composable
fun CremaCard(
    modifier: Modifier = Modifier,
    container: Color = MaterialTheme.colorScheme.surfaceContainer,
    shape: Shape = MaterialTheme.shapes.medium, // 12dp; pass shapes.large (16) for tiles
    border: BorderStroke? = null, // e.g. active/selected card → 1dp primary
    content: @Composable ColumnScope.() -> Unit,
) {
    Surface(
        modifier = modifier,
        shape = shape,
        color = container,
        border = border,
        content = { Column(content = content) },
    )
}

/**
 * A settings-row range slider with a mono value readout — the sibling of
 * [CremaStepper] for values where sweeping a range beats nudging (the fan
 * threshold's 0–60 °C). Drags snap to [step]; [onCommit] fires ONCE on
 * release with the final value — not per drag tick — so a caller can hang a
 * confirm dialog off it. The readout tracks the drag live; a cancelled
 * commit re-renders from the unchanged [value].
 */
@Composable
fun CremaSlider(
    value: Float,
    onCommit: (Float) -> Unit,
    min: Float,
    max: Float,
    modifier: Modifier = Modifier,
    step: Float = 1f,
    fmt: (Float) -> String = { fmt("%.0f", it) },
) {
    // Keyed on value so an external change (restore, another device) resets
    // any stale drag state.
    var drag by remember(value) { mutableStateOf<Float?>(null) }
    val shown = drag ?: value
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        modifier = modifier,
    ) {
        Slider(
            value = shown,
            onValueChange = { raw ->
                // Continuous track, values snapped to the step — avoids the 60
                // tick dots M3 draws for discrete `steps`.
                drag = (kotlin.math.round((raw - min) / step) * step + min).coerceIn(min, max)
            },
            onValueChangeFinished = {
                val v = drag
                drag = null
                if (v != null && v != value) onCommit(v)
            },
            valueRange = min..max,
            modifier = Modifier.width(180.dp),
        )
        Text(
            fmt(shown),
            style = TextStyle(fontFamily = JetBrainsMono, fontSize = 13.sp, fontFeatureSettings = "tnum"),
            color = MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.widthIn(min = 64.dp),
            textAlign = androidx.compose.ui.text.style.TextAlign.End,
        )
    }
}

// ── Confirm dialog — the one confirm anatomy (X44) ──────────────────────────
// A port of the PWA `confirmAction` contract onto an M3 AlertDialog (M3 gives
// scrim/elevation/back-dismiss/a11y for free). Caller owns visibility: render
// inside `if (showConfirm) { … }`, clear the flag in both onConfirm and
// onDismiss. This is the confirm adapter (#602, #680): pass the [ConfirmAction]
// and the core's table (`confirm_gate`) gives its gate — destructive or not,
// and a word to type, matched exactly or in any case. Without an action it's a
// plain question: nothing here can make one destructive or typed by hand.
// scripts/check-confirm-gates.sh backs that up.
//
// The anatomy is the same on both shells (X44): no icon (so M3 always uses its
// start-aligned layout), a question title in the serif face, the body naming
// the object, any choice inside this one dialog ([extra]), a typed word once —
// in the field — then dismiss and the action. The action is red only when the
// core marks it dangerous. Over an editor the dismiss reads "Keep editing".
// Pass `onCancel` when the second button is an answer of its own, distinct
// from dismissing (back / tap outside) — e.g. the catalogue clash prompt's
// "Use catalogue" vs dismiss = apply nothing.
@Composable
fun CremaConfirmDialog(
    title: String,
    body: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    confirmLabel: String = "Confirm",
    cancelLabel: String = "Cancel",
    /** The action this confirms: its gate comes from the core's table. Null asks a plain question. */
    action: ConfirmAction? = null,
    /** Choices or shell-only lines under the body, above the typed field (e.g. "Also delete on Visualizer"). */
    extra: (@Composable () -> Unit)? = null,
    /** The second button's action; defaults to [onDismiss]. */
    onCancel: () -> Unit = onDismiss,
    /** False keeps the confirm button disabled, whatever else allows it. */
    armed: Boolean = true,
) {
    coffee.crema.ui.brewlog.CoversBrew()
    val gate = remember(action) { action?.let(::confirmGate) }
    val word = gate?.level?.typedWord()
    val isDanger = gate?.danger == true
    var typed by remember { mutableStateOf("") }
    val confirmEnabled = armed && (gate == null || typedMatches(gate, typed))
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        tonalElevation = 0.dp,
        shape = MaterialTheme.shapes.large,
        title = {
            Text(
                title,
                style = MaterialTheme.typography.headlineSmall,
                color = MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.Start,
                modifier = Modifier.fillMaxWidth(),
            )
        },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                extra?.invoke()
                if (gate != null && word != null) {
                    val hint = typedFieldLabel(gate)
                    val caseOnly = typedCaseOnly(gate, typed)
                    OutlinedTextField(
                        value = typed,
                        onValueChange = { typed = it },
                        singleLine = true,
                        label = { Text(hint) },
                        supportingText = if (caseOnly) ({ Text(typedCaseHelp(word)) }) else null,
                        keyboardOptions = KeyboardOptions(
                            capitalization = if (gate.ignoreCase) {
                                androidx.compose.ui.text.input.KeyboardCapitalization.None
                            } else {
                                androidx.compose.ui.text.input.KeyboardCapitalization.Characters
                            },
                            keyboardType = if (word.all(Char::isDigit)) KeyboardType.Number else KeyboardType.Text,
                            autoCorrectEnabled = false,
                        ),
                        modifier = Modifier.fillMaxWidth().testTag("confirm-typed"),
                    )
                }
            }
        },
        confirmButton = {
            CremaButton(onClick = onConfirm, variant = CremaButtonVariant.Text, danger = isDanger, enabled = confirmEnabled, label = confirmLabel)
        },
        // Cancel stays neutral (onSurfaceVariant) so it doesn't compete with the
        // warm copper/rose confirm — the action should be the only tinted one.
        dismissButton = {
            TextButton(
                onClick = onCancel,
                colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onSurfaceVariant),
            ) { Text(cancelLabel, style = MaterialTheme.typography.labelLarge) }
        },
    )
}

/** A checkbox inside a confirm (X44): one choice, its label the whole tap target. */
@Composable
fun ConfirmCheckbox(checked: Boolean, label: String, onChange: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    Row(
        modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { onChange(!checked) }.testTag("confirm-check"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        androidx.compose.material3.Checkbox(checked = checked, onCheckedChange = onChange)
        Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface, modifier = Modifier.weight(1f))
    }
}

/** The typed field's words for [gate]: "Type ERASE to confirm", plus "(any case)" where any case matches (X44). */
fun typedFieldLabel(gate: ConfirmGate): String {
    val word = gate.level.typedWord() ?: return ""
    return "Type $word to confirm" + if (gate.ignoreCase) " (any case)" else ""
}

/** The right letters in the wrong case, for an exact word: the field then says how to fix it. */
fun typedCaseOnly(gate: ConfirmGate, typed: String): Boolean {
    val word = gate.level.typedWord() ?: return false
    return !gate.ignoreCase && word.any(Char::isLetter) && !typedMatches(gate, typed) && typed.trim().equals(word, ignoreCase = true)
}

/** The helper line under a wrong-case word: "Use capitals: ERASE". */
fun typedCaseHelp(word: String): String =
    if (word == word.uppercase()) "Use capitals: $word" else "Match the case: $word"

/** The word a [ConfirmLevel] asks the user to type, or null. */
fun ConfirmLevel.typedWord(): String? = (this as? ConfirmLevel.Typed)?.content

private val gateJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

/** The core's gate for [action] (#602): its level, danger and typed-word rule. */
fun confirmGate(
    action: ConfirmAction,
    core: (String) -> String = { coffee.crema.core.confirmGateJson(it) },
): ConfirmGate = gateJson.decodeFromString(
    ConfirmGate.serializer(),
    core(gateJson.encodeToString(ConfirmAction.serializer(), action)),
)

/** Whether [typed] passes [gate]'s word: trimmed, in any case where the gate allows. True when it asks for none. */
fun typedMatches(gate: ConfirmGate, typed: String): Boolean {
    val word = gate.level.typedWord() ?: return true
    return typed.trim().equals(word, ignoreCase = gate.ignoreCase)
}

// ── Overflow (⋮) menu — circular tonal kebab + bordered anchored popup ───────
// The Android answer to the proto's M3OverflowMenu. Inline icons handle the
// frequent actions on a card; this kebab carries the low-frequency / destructive
// rest (Export, Freeze, Archive, Delete) so the touch row stays short. `danger`
// items render in the error color. Built on [CremaAnchoredPopup] + a bordered
// surfaceContainerHigh card (the same chrome as the Brew header pickers) so the
// menu reads against the dark page instead of vanishing like the stock M3
// DropdownMenu did on same-tone backgrounds.
data class OverflowItem(
    val icon: String,
    val label: String,
    val onClick: () -> Unit,
    val danger: Boolean = false,
    val enabled: Boolean = true,
)

@Composable
fun CremaOverflowMenu(items: List<OverflowItem>, icon: String = "dots-three-vertical") {
    var open by remember { mutableStateOf(false) }
    Box {
        // Circular tonal trigger — matches the card's other FilledTonalIconButtons
        // (the bare IconButton had no circle and read as a stray glyph).
        FilledTonalIconButton(onClick = { open = true }) { PhIcon(icon, sizeDp = 20) }
        CremaAnchoredPopup(expanded = open, onDismiss = { open = false }) {
            CremaMenuSurface(Modifier.widthIn(min = 200.dp, max = 280.dp)) {
                items.forEach { item ->
                    CremaMenuItem(
                        label = item.label,
                        onClick = { open = false; item.onClick() },
                        leadingIcon = item.icon,
                        danger = item.danger,
                        enabled = item.enabled,
                    )
                }
            }
        }
    }
}

// ── Anchored popup — a bordered card pinned just below a tap anchor ──────────
// The reusable substrate for the Brew header pickers (proto .bh-pop) and any
// similar "tap a block → bordered popover card" surface. Unlike M3's
// ExposedDropdownMenu it (a) carries NO chrome of its own — the caller supplies
// the bordered Surface so the card reads against same-tone backgrounds, and
// (b) lets the caller bound height + scroll + pin a footer internally.
//
// Positioning: the popup's top-left is placed at the anchor's bottom-left plus
// an 8dp gap (proto `top: calc(100% + 8px); left: 0`). If the card would spill
// past the window bottom it flips ABOVE the anchor (its bottom 8dp above the
// anchor top); the x is clamped so the card stays on-screen. focusable = true
// so the first tap outside dismisses (onDismiss) and back closes it.
//
// USAGE: wrap the anchor block + this call in a `Box` so the Popup anchors to
// that Box's bounds, e.g.
//   Box { AnchorBlock(); CremaAnchoredPopup(open, { open = false }) { Card() } }
@Composable
fun CremaAnchoredPopup(
    expanded: Boolean,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    gap: androidx.compose.ui.unit.Dp = 8.dp,
    content: @Composable () -> Unit,
) {
    if (!expanded) return
    coffee.crema.ui.brewlog.CoversBrew()
    val gapPx = with(androidx.compose.ui.platform.LocalDensity.current) { gap.roundToPx() }
    val provider = remember(gapPx) {
        object : PopupPositionProvider {
            override fun calculatePosition(
                anchorBounds: IntRect,
                windowSize: IntSize,
                layoutDirection: LayoutDirection,
                popupContentSize: IntSize,
            ): IntOffset {
                // x: left-align to the anchor, clamped on-screen.
                val maxX = (windowSize.width - popupContentSize.width).coerceAtLeast(0)
                val x = anchorBounds.left.coerceIn(0, maxX)
                // y: below the anchor; flip above if it would overflow the bottom.
                val below = anchorBounds.bottom + gapPx
                val y = if (below + popupContentSize.height <= windowSize.height) {
                    below
                } else {
                    (anchorBounds.top - gapPx - popupContentSize.height)
                        .coerceAtLeast(0)
                }
                return IntOffset(x, y)
            }
        }
    }
    Popup(
        popupPositionProvider = provider,
        onDismissRequest = onDismiss,
        properties = PopupProperties(focusable = true),
    ) {
        // A no-op Box wrapper so callers can pass a sizing/test modifier; the
        // card itself (Surface + border) is supplied by `content`.
        Box(modifier) { content() }
    }
}

// ── Switch ──────────────────────────────────────────────────────────────────
@Composable
fun CremaSwitch(checked: Boolean, onCheckedChange: (Boolean) -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    Switch(checked = checked, onCheckedChange = onCheckedChange, modifier = modifier, enabled = enabled)
}

// ── Segmented button (single-select) ────────────────────────────────────────
data class SegOption(val id: String, val label: String, val enabled: Boolean = true)

@Composable
fun CremaSegmentedButton(
    options: List<SegOption>,
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    /** Denser pill for tight rows (e.g. the phone phase editor): shorter, tighter
     *  padding, smaller label, no check icon (selection reads from the fill), and
     *  equal-width segments. Give the caller's [modifier] a fixed width (e.g.
     *  `Modifier.width(176.dp)`) so a set of compact pills line up. */
    compact: Boolean = false,
    /** Uniform segments. With [groupWidth] null the row self-sizes to its own
     *  widest segment × count; pass a [groupWidth] to pin every toggle in a
     *  settings group to one shared width so they all line up (the weighted
     *  segments split it evenly). Either way the selection check icon is dropped
     *  so the width never jitters. Used by the settings toggles. */
    uniform: Boolean = false,
    groupWidth: Dp? = null,
    /** Stretch the segments to fill the available width — for a stacked settings
     *  row where the pill sits full-width under its title. */
    fillWidth: Boolean = false,
) {
    val even = uniform || groupWidth != null || fillWidth
    val rowMod = when {
        fillWidth -> modifier.fillMaxWidth()
        groupWidth != null -> modifier.width(groupWidth)
        uniform -> modifier.width(IntrinsicSize.Max)
        else -> modifier
    }
    SingleChoiceSegmentedButtonRow(rowMod) {
        options.forEachIndexed { i, o ->
            SegmentedButton(
                enabled = enabled && o.enabled,
                selected = value == o.id,
                onClick = { onChange(o.id) },
                shape = SegmentedButtonDefaults.itemShape(i, options.size),
                modifier = when {
                    compact -> Modifier.weight(1f).requiredHeight(32.dp)
                    even -> Modifier.weight(1f)
                    else -> Modifier
                },
                contentPadding = if (compact) PaddingValues(horizontal = 10.dp, vertical = 0.dp) else SegmentedButtonDefaults.ContentPadding,
                icon = if (compact || even) ({}) else ({ SegmentedButtonDefaults.Icon(value == o.id) }),
                label = {
                    if (compact) Text(o.label, maxLines = 1, style = MaterialTheme.typography.labelMedium)
                    else Text(o.label, maxLines = 1)
                },
            )
        }
    }
}

// A compact split (segmented) switch with a per-segment count badge — the Beans
// page's Bags/Roasters toggle. A bordered pill groups the segments into one
// unit; the active segment gets a neutral wash and its count pill turns copper,
// the same treatment as CremaFilterChip. Shorter than the M3 SegmentedButton.
data class TabOption(val id: String, val label: String, val count: Int? = null, /** A green dot: it is connected. */ val live: Boolean = false)

@Composable
fun CremaTabSwitch(
    options: List<TabOption>,
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier
            .clip(RoundedCornerShape(999.dp))
            .border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(999.dp))
            .padding(2.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        options.forEach { o ->
            val selected = value == o.id
            val fg = if (selected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.55f)
            Row(
                Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(if (selected) MaterialTheme.colorScheme.onSurface.copy(alpha = 0.08f) else Color.Transparent)
                    .clickable { onChange(o.id) }
                    .padding(horizontal = 12.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                Text(
                    o.label,
                    style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp, fontWeight = if (selected) FontWeight.Medium else FontWeight.Normal),
                    color = fg,
                )
                if (o.live) Box(Modifier.size(7.dp).clip(CircleShape).background(CremaTheme.telemetry.success))
                if (o.count != null) {
                    Box(
                        Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f))
                            .padding(horizontal = 6.dp, vertical = 1.dp),
                    ) {
                        Text(
                            "${o.count}",
                            style = TextStyle(fontFamily = JetBrainsMono, fontSize = 10.sp, fontFeatureSettings = "tnum"),
                            color = if (selected) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.45f),
                        )
                    }
                }
            }
        }
    }
}

// ── Chips ─────────────────────────────────────────────────────────────────
@Composable
fun CremaFilterChip(
    label: String,
    selected: Boolean,
    modifier: Modifier = Modifier,
    count: Int? = null,
    icon: String? = null,
    // A trailing glyph (e.g. "x" on a dismissible scope chip). When set, the
    // label is single-line and ellipsizes so the glyph is never pushed out.
    trailingIcon: String? = null,
    onClick: () -> Unit,
) {
    // PWA `.pp-tag`: a borderless ghost chip — faint label, subtle wash when
    // active — with a faint count pill (`.pp-tag-count`) that turns copper when
    // selected. NOT the bordered M3 FilterChip.
    val fg = if (selected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.6f)
    Row(
        modifier
            .clip(RoundedCornerShape(999.dp))
            .background(if (selected) MaterialTheme.colorScheme.onSurface.copy(alpha = 0.06f) else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (icon != null) PhIcon(icon, sizeDp = 15, tint = fg)
        if (trailingIcon != null) {
            Text(
                label,
                style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp),
                color = fg,
                maxLines = 1,
                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
        } else {
            Text(label, style = MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp), color = fg)
        }
        if (count != null) {
            Box(
                Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f))
                    .padding(horizontal = 6.dp, vertical = 1.dp),
            ) {
                Text(
                    "$count",
                    style = TextStyle(fontFamily = JetBrainsMono, fontSize = 10.sp, fontFeatureSettings = "tnum"),
                    color = if (selected) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.45f),
                )
            }
        }
        if (trailingIcon != null) PhIcon(trailingIcon, sizeDp = 14, tint = fg)
    }
}

/** A number changed for this cup is italic, and its colour the primary (#1494). */
internal fun TextStyle.changedForCup(changed: Boolean): TextStyle = if (changed) copy(fontStyle = androidx.compose.ui.text.font.FontStyle.Italic) else this

// ── Value + unit — mono value with a small, faint, baseline-aligned unit ─────
// The PWA `.pp-metric-val em` / readout-unit pattern: unit is ~0.7× the value,
// dimmed, and baseline-aligned (the "subscript" the cards/history/brew share).
@Composable
fun CremaValueUnit(
    value: String,
    unit: String?,
    modifier: Modifier = Modifier,
    valueSize: androidx.compose.ui.unit.TextUnit = 14.sp,
    valueColor: Color = MaterialTheme.colorScheme.onSurface,
    // Unit size + face vary by context in the PWA: stat tiles use a SANS unit at
    // half the value size (.hi-stat-val em = 11px on 22px); metric/row values use a
    // mono unit ~0.7x. Defaults preserve the original mono 0.72x behaviour.
    unitSize: androidx.compose.ui.unit.TextUnit = valueSize * 0.72f,
    unitSans: Boolean = false,
    // Gap between the value and its unit. A hair wider than the PWA's 1px so the
    // unit (esp. word units like "shots") doesn't crowd the value.
    unitGap: androidx.compose.ui.unit.Dp = 3.dp,
    /** Another value than the recipe's, for this cup (#1494): copper and italic. */
    changed: Boolean = false,
) {
    Row(modifier) {
        Text(
            value,
            style = TextStyle(fontFamily = JetBrainsMono, fontSize = valueSize, fontFeatureSettings = "tnum").changedForCup(changed),
            color = if (changed) MaterialTheme.colorScheme.primary else valueColor,
            maxLines = 1,
            softWrap = false,
            modifier = Modifier.alignByBaseline(),
        )
        if (!unit.isNullOrEmpty()) {
            Text(
                unit,
                style = TextStyle(fontFamily = if (unitSans) HankenGrotesk else JetBrainsMono, fontSize = unitSize),
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.5f),
                maxLines = 1,
                softWrap = false,
                modifier = Modifier.alignByBaseline().padding(start = unitGap),
            )
        }
    }
}

/**
 * Tap-to-edit number readout (web-shell parity — every stepper value is typeable).
 * Shows [content] (the formatted value); tapping it swaps to an inline keyboard
 * field pre-filled with the raw value. On Done or focus-loss it parses (comma-
 * tolerant for es-ES and other comma-decimal locales), clamps to [min]..[max], and
 * commits via [onCommit]. Used by [CremaStepper] and the phone Quick-Controls cell.
 */
/** What a tap-to-edit field commits ([typedValue]). */
internal sealed interface TypedValue {
    data class Number(val value: Double) : TypedValue
    data class Text(val text: String) : TypedValue
}

/**
 * What typed [text] commits: the number [parse] reads (default: a
 * comma-tolerant decimal), else, with [acceptText], the trimmed text (a text
 * grind, "2.1.3", the core's rule that a grind that isn't a plain number is
 * Brew's grind as typed, #28); null for blank or nothing to take.
 */
internal fun typedValue(text: String, parse: ((String) -> Double?)?, acceptText: Boolean = false): TypedValue? {
    val number = if (parse != null) parse(text) else text.trim().replace(',', '.').toDoubleOrNull()
    if (number != null && number.isFinite()) return TypedValue.Number(number)
    val trimmed = text.trim()
    return if (acceptText && parse != null && trimmed.isNotEmpty()) TypedValue.Text(trimmed) else null
}

/**
 * What becomes of a number still being typed in a sheet as its field goes.
 * Closing the sheet by hand takes it, as Done does. Once the sheet [mayStay]
 * no longer, it closes by itself and the number is dropped. Asked then, not
 * as the sheet was last drawn: the page under it may have gone too.
 */
class SheetDrafts(val mayStay: () -> Boolean)

/** The open sheet's, for the numbers in it; null: they are always taken. */
val LocalSheetDrafts = androidx.compose.runtime.staticCompositionLocalOf<SheetDrafts?> { null }

@Composable
fun TapToEditValue(
    value: Double,
    min: Double,
    max: Double,
    onCommit: (Double) -> Unit,
    editStyle: TextStyle,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    /** False keeps a typed value outside [min]..[max] as typed (a grind, #488:
     *  values are never clamped; the caller warns). */
    clampTyped: Boolean = true,
    /** Reads the typed text as a number, null when it isn't one. With it the
     *  field takes any text and starts from [editText]: a grind reads "4⅓"
     *  and "4 1/3" through the core (#488). Default: a comma-tolerant decimal. */
    parse: ((String) -> Double?)? = null,
    /** The field's starting text for [value] when [parse] is set (the grind's own text, "4⅓"). */
    editText: ((Double) -> String)? = null,
    /** The full keyboard instead of the decimal pad (a thirds scale: "4 1/3", [editKeyboardType]). */
    fullKeyboard: Boolean = false,
    /** The field's starting text when it isn't [editText]'s of [value] (a text grind as it is, "2.1.3"). */
    initialText: String? = null,
    /** Takes typed text [parse] doesn't read as a number (Brew's text grind, #28); null drops it. */
    onText: ((String) -> Unit)? = null,
    /**
     * Every number typed so far, before Done or focus loss (clamped as a
     * commit would be): shot detail's draft takes the dose as it's typed, so
     * the leave guard sees it and a Save before the field commits keeps it
     * (PR #1014 review 8). Null: only the commit counts.
     */
    onTyping: ((Double) -> Unit)? = null,
    /** A blank start: Done on its offered text commits it as it is. */
    commitUnchanged: Boolean = false,
    /** The field opened. */
    onOpen: (() -> Unit)? = null,
    /** What the number is: its unit, and whose it is. When it changes, a half-typed one is dropped, never taken as the new one's. */
    editKey: Any? = null,
    content: @Composable () -> Unit,
) {
    var editing by remember(editKey) { mutableStateOf(false) }
    val keyNow by rememberUpdatedState(editKey)
    val drafts = LocalSheetDrafts.current
    if (!editing) {
        Box(
            modifier.clickable(
                enabled = enabled,
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
            ) { editing = true; onOpen?.invoke() },
        ) { content() }
        return
    }
    val focus = remember { FocusRequester() }
    // Only commit on focus LOSS once the field has actually held focus — the field
    // gets an initial onFocusChanged(false) on attach, before requestFocus lands,
    // which would otherwise immediately revert out of edit mode.
    var hadFocus by remember { mutableStateOf(false) }
    val opened = remember {
        when {
            parse != null && initialText != null -> initialText
            parse != null && editText != null -> editText(value)
            value == kotlin.math.floor(value) -> fmt("%.0f", value)
            else -> (kotlin.math.round(value * 100) / 100.0).toString()
        }
    }
    var text by remember { mutableStateOf(opened) }
    fun commit() {
        if (!editing) return
        editing = false
        // The field goes with its key, and may still say it lost the focus.
        if (editKey != keyNow || drafts?.mayStay?.invoke() == false) return
        // Left as it opened, it is no edit: a stored value outside the range
        // is never clamped by a look (#1274).
        if (!commitUnchanged && text.trim() == opened.trim()) return
        when (val typed = typedValue(text, parse, acceptText = onText != null)) {
            is TypedValue.Number -> onCommit(if (clampTyped) typed.value.coerceIn(min, max) else typed.value)
            is TypedValue.Text -> onText?.invoke(typed.text)
            null -> Unit
        }
    }
    BasicTextField(
        value = text,
        onValueChange = { new ->
            text = when {
                parse != null -> new
                // A field that takes negatives keeps a leading minus (#1274 review).
                min < 0 && new.trimStart().startsWith('-') ->
                    "-" + new.trimStart().drop(1).filter { it.isDigit() || it == '.' || it == ',' }
                else -> new.filter { it.isDigit() || it == '.' || it == ',' }
            }
            onTyping?.let { report ->
                (typedValue(text, parse) as? TypedValue.Number)?.let { n -> report(if (clampTyped) n.value.coerceIn(min, max) else n.value) }
            }
        },
        singleLine = true,
        enabled = enabled,
        textStyle = editStyle.copy(textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurface),
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        keyboardOptions = KeyboardOptions(keyboardType = editKeyboardType(fullKeyboard), imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { commit() }),
        modifier = modifier
            .widthIn(min = 56.dp)
            .focusRequester(focus)
            .onFocusChanged { st -> if (st.isFocused) hadFocus = true else if (hadFocus) commit() },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}

// ── Filter-bar group label + divider (PWA `.pp-tag-grouplabel` / `.pp-tag-divider`)
// A dimmed uppercase category label and a short vertical hairline between filter
// groups (STATUS · ROAST · …).
@Composable
fun CremaFilterGroupLabel(text: String, modifier: Modifier = Modifier) {
    Text(
        text.uppercase(),
        modifier = modifier.padding(horizontal = 2.dp),
        style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.6.sp),
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.4f),
    )
}

// A full-height hairline between filter groups. Stretches to the row height
// (PWA .bn-tabs-divider: align-self: stretch) — place inside a Row given a
// bounded height (e.g. Modifier.height(IntrinsicSize.Min)).
@Composable
fun CremaFilterDivider(modifier: Modifier = Modifier) {
    Box(
        modifier
            .padding(horizontal = 6.dp, vertical = 3.dp)
            .fillMaxHeight()
            .width(1.dp)
            .background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.12f)),
    )
}

// ── Optional-config dot toggle (PWA .pe-num-dot / .qsplit-dot) ───────────────
// A small circular button that enables/disables an optional setting: filled
// copper when ON, a hollow grey ring when OFF. Pair with Modifier.alpha(0.4) on
// the control it gates. The hit target is padded out around the 9dp visual dot.
/** [label]: what it turns on and off, and how it is, for accessibility services. */
@Composable
fun CremaDotToggle(on: Boolean, onToggle: () -> Unit, modifier: Modifier = Modifier, label: String? = null) {
    Box(
        // 16dp keeps the dot header the same height as a plain eyebrow, so dot
        // and non-dot tiles line up in the Target + Limits row.
        modifier.size(16.dp).clip(CircleShape).clickable(onClick = onToggle).fieldName(label),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .size(9.dp)
                .clip(CircleShape)
                .background(if (on) MaterialTheme.colorScheme.primary else Color.Transparent)
                .border(
                    1.dp,
                    if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.35f),
                    CircleShape,
                ),
        )
    }
}

// ── Connection status dot — 10dp; ON = success fill, OFF = hairline ring. ─────
// A non-interactive read-out (vs the interactive CremaDotToggle above) — both
// settings shells use it for GATT/scale/grinder connection state.
@Composable
fun CremaStatusDot(on: Boolean, modifier: Modifier = Modifier) {
    if (on) {
        Box(modifier.size(10.dp).clip(CircleShape).background(CremaTheme.telemetry.success))
    } else {
        Box(modifier.size(10.dp).clip(CircleShape).border(1.5.dp, MaterialTheme.colorScheme.outline, CircleShape))
    }
}

// ── Empty state — one centred placeholder for the library / log / scale screens.
// Optional [icon] disc on top, the [message] line, an optional [description]
// sentence, and an optional [action] (e.g. an Import button). One type scale for
// the message across both shells (was titleLarge on tablet vs titleSmall on phone).
@Composable
fun CremaEmptyState(
    message: String,
    modifier: Modifier = Modifier,
    icon: String? = null,
    description: String? = null,
    action: (@Composable () -> Unit)? = null,
) {
    Column(
        modifier,
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (icon != null) {
            Surface(shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHighest, modifier = Modifier.size(56.dp)) {
                Box(contentAlignment = Alignment.Center) { PhIcon(icon, sizeDp = 28, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
        }
        Text(
            message,
            style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.Medium),
            color = MaterialTheme.colorScheme.onSurface,
            textAlign = TextAlign.Center,
        )
        if (description != null) {
            Text(
                description,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
        }
        if (action != null) {
            Spacer(Modifier.height(4.dp))
            action()
        }
    }
}

// Header for an optional config block: the dot toggle + an eyebrow label. The
// caller greys out the gated control with Modifier.alpha(if (on) 1f else 0.4f).
@Composable
fun CremaOptionalHeader(label: String, on: Boolean, onToggle: () -> Unit, modifier: Modifier = Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(7.dp)) {
        CremaDotToggle(on, onToggle)
        Eyebrow(label, color = if (on) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.45f))
    }
}

// ── Split label (PWA QuickSplitLabel) ────────────────────────────────────────
// An eyebrow-style label that's also a selector: [dot?] PREFIX  OPT | OPT, where
// the active option is copper-underlined. Used for the segment editor's Temp
// (Coffee|Water), Exit (Pressure|Flow) etc. `dot` adds the optional enable toggle.
data class SplitOption(
    val id: String,
    val label: String,
    val icon: String? = null,
    /** While active, a tap opens the label's menu ([CremaSplitLabel]'s
     *  `onMenu`) instead of doing nothing; a caret marks it. The first tap
     *  selects it like any option. */
    val menu: Boolean = false,
)

@Composable
fun CremaSplitLabel(
    prefix: String,
    modifier: Modifier = Modifier,
    options: List<SplitOption> = emptyList(),
    value: String? = null,
    onChange: ((String) -> Unit)? = null,
    dot: Boolean = false,
    dotOn: Boolean = false,
    onDot: (() -> Unit)? = null,
    // When set, a leading icon stands in for the text [prefix] — saves width in
    // tight cells (e.g. the 7" profile-segment row's Temp/Exit headers).
    icon: String? = null,
    // The gate of the setting the dot toggles (spec §7.6).
    dotGate: RowGate = RowGate.Open,
    // The dot's name for accessibility services.
    dotLabel: String? = null,
    // An active `menu` option was tapped again: open its menu.
    onMenu: ((String) -> Unit)? = null,
    // What a tap on an active `menu` option does, for accessibility services.
    menuLabel: String? = null,
) {
    val style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.5.sp)
    val copper = MaterialTheme.colorScheme.primary
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (dot) CremaDotToggle(dotOn, { onDot?.invoke() }, Modifier.gated(dotGate), dotLabel)
        // A leading icon (when given) replaces the text prefix; otherwise the prefix
        // carries the same 3dp bottom padding the options use to clear their
        // underline, so prefix + options share a baseline (no high options). Blank
        // prefix + no icon (e.g. the Dose|Grind header) renders options only.
        when {
            icon != null -> PhIcon(icon, sizeDp = 13, tint = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.6f), modifier = Modifier.padding(bottom = 2.dp))
            prefix.isNotBlank() -> Text(prefix.uppercase(), style = style, color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.55f), maxLines = 1, softWrap = false, modifier = Modifier.padding(bottom = 3.dp))
        }
        if (options.isNotEmpty()) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                options.forEachIndexed { i, o ->
                    val active = value == o.id
                    if (o.icon != null) {
                        // Icon option (segment-row Temp/Exit toggles) — far narrower
                        // than text: active = copper, inactive = dim, no "|" rule.
                        PhIcon(
                            o.icon,
                            sizeDp = 15,
                            tint = if (active) copper else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.32f),
                            modifier = Modifier
                                .clip(RoundedCornerShape(4.dp))
                                .clickable(enabled = !active && onChange != null) { onChange?.invoke(o.id) }
                                .padding(2.dp),
                        )
                    } else {
                        if (i > 0) Text("|", style = style, color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.18f), modifier = Modifier.padding(bottom = 3.dp))
                        if (o.menu && active) {
                            // The active menu option: its word and a caret, both
                            // underlined; a tap opens the menu.
                            Row(
                                Modifier
                                    .clip(RoundedCornerShape(2.dp))
                                    .clickable(enabled = onMenu != null, onClickLabel = menuLabel, role = Role.DropdownList) { onMenu?.invoke(o.id) }
                                    .padding(bottom = 3.dp)
                                    .drawBehind {
                                        val sw = 1.5.dp.toPx()
                                        drawLine(copper, Offset(0f, size.height - sw), Offset(size.width, size.height - sw), strokeWidth = sw)
                                    },
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(2.dp),
                            ) {
                                Text(o.label.uppercase(), style = style, color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.85f), maxLines = 1, softWrap = false)
                                PhIcon("caret-down", sizeDp = 9, tint = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.6f))
                            }
                            return@forEachIndexed
                        }
                        Text(
                            o.label.uppercase(),
                            style = style,
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (active) 0.85f else 0.32f),
                            maxLines = 1,
                            softWrap = false,
                            modifier = Modifier
                                .clip(RoundedCornerShape(2.dp))
                                .clickable(enabled = !active && onChange != null) { onChange?.invoke(o.id) }
                                .padding(bottom = 3.dp)
                                .drawBehind {
                                    if (active) {
                                        val sw = 1.5.dp.toPx()
                                        drawLine(copper, Offset(0f, size.height - sw), Offset(size.width, size.height - sw), strokeWidth = sw)
                                    }
                                },
                        )
                    }
                }
            }
        }
    }
}

// ── Text field — label-above + filled input (PWA form style) ─────────────────
// A calmer alternative to M3's floating-label OutlinedTextField for forms: a
// sentence-case label over a filled, 1dp-bordered, 8dp-rounded input box.
@Composable
fun CremaTextField(
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    /** Blank = no header line (the host row already carries the title). */
    label: String = "",
    placeholder: String? = null,
    singleLine: Boolean = true,
    minLines: Int = 1,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    /** e.g. `PasswordVisualTransformation()` for a secret field. */
    visualTransformation: androidx.compose.ui.text.input.VisualTransformation = androidx.compose.ui.text.input.VisualTransformation.None,
    keyboardActions: androidx.compose.foundation.text.KeyboardActions = androidx.compose.foundation.text.KeyboardActions.Default,
    /** Autofill hint (e.g. `ContentType.Username` / `ContentType.Password`), so a password manager can fill it. */
    contentType: androidx.compose.ui.autofill.ContentType? = null,
    /** The field's name for TalkBack, when its title is in the host row and not in [label]; else [label], else [placeholder]. */
    fieldName: String? = null,
    /** Set while the machine counts in this field: read-only, in this color. */
    liveColor: Color? = null,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (label.isNotEmpty()) Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Box(
            Modifier.fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerHigh)
                .border(1.dp, liveColor ?: MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(8.dp))
                .padding(horizontal = 12.dp, vertical = 11.dp),
        ) {
            if (value.isEmpty() && placeholder != null) {
                Text(placeholder, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.4f))
            }
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                readOnly = liveColor != null,
                singleLine = singleLine,
                minLines = minLines,
                keyboardOptions = keyboardOptions,
                keyboardActions = keyboardActions,
                visualTransformation = visualTransformation,
                textStyle = MaterialTheme.typography.bodyMedium.copy(color = liveColor ?: MaterialTheme.colorScheme.onSurface),
                cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                modifier = Modifier.fillMaxWidth().then(
                    if (contentType != null) Modifier.semantics { this.contentType = contentType } else Modifier,
                ).fieldName(fieldName ?: label.ifEmpty { null } ?: placeholder),
            )
        }
    }
}

// ── Date field — read-only filled field that opens a Material date picker ────
// Same chrome as CremaTextField but tap-to-pick. `minDate`/`maxDate` (ISO
// yyyy-MM-dd) constrain the selectable range (e.g. opened ≥ roasted, ≤ today).
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CremaDateField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    placeholder: String = "Pick a date",
    minDate: String? = null,
    maxDate: String? = null,
) {
    var open by remember { mutableStateOf(false) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Box(
            Modifier.fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerHigh)
                .border(1.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(8.dp))
                .clickable { open = true }
                .padding(horizontal = 12.dp, vertical = 11.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Text(
                    value.ifBlank { placeholder },
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (value.isBlank()) MaterialTheme.colorScheme.onSurface.copy(alpha = 0.4f) else MaterialTheme.colorScheme.onSurface,
                )
                PhIcon("calendar", sizeDp = 16, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
    if (open) {
        CremaDatePickerDialog(
            value = value,
            clearable = value.isNotBlank(),
            minDate = minDate,
            maxDate = maxDate,
            onPick = onValueChange,
            onDismiss = { open = false },
        )
    }
}

/** The Material date picker over an ISO yyyy-MM-dd value; Clear picks "". */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CremaDatePickerDialog(
    value: String,
    clearable: Boolean,
    minDate: String?,
    maxDate: String?,
    onPick: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    fun isoToMillis(iso: String): Long? =
        runCatching { LocalDate.parse(iso).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() }.getOrNull()

    val minMs = minDate?.let { isoToMillis(it) }
    val maxMs = maxDate?.let { isoToMillis(it) }
    val state = rememberDatePickerState(
        initialSelectedDateMillis = value.ifBlank { null }?.let { isoToMillis(it) },
        selectableDates = object : SelectableDates {
            override fun isSelectableDate(utcTimeMillis: Long): Boolean {
                if (minMs != null && utcTimeMillis < minMs) return false
                if (maxMs != null && utcTimeMillis > maxMs) return false
                return true
            }
        },
    )
    DatePickerDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton(onClick = {
                state.selectedDateMillis?.let {
                    onPick(Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate().toString())
                }
                onDismiss()
            }) { Text("OK") }
        },
        dismissButton = {
            Row {
                if (clearable) TextButton(onClick = { onPick(""); onDismiss() }) { Text("Clear") }
                TextButton(onClick = onDismiss) { Text("Cancel") }
            }
        },
    ) { DatePicker(state = state) }
}

// ── Date + time field — [CremaDateField]'s chrome, split in two ──────────────
// One box the width of a form cell: the date half opens the date picker, the
// time half a time picker. Null means now: the halves read Today and Now, and
// [clearable] lets the date picker's Clear go back to that. Dates after today
// aren't offered; a later time today is the caller's to refuse.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CremaDateTimeField(
    valueMs: Long?,
    onValueChange: (Long?) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    clearable: Boolean = false,
) {
    val context = LocalContext.current
    val timeFormat = remember(context) { android.text.format.DateFormat.getTimeFormat(context) }
    val dateFormat = remember { DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM) }
    val dateText = valueMs?.let { localDateOf(it).format(dateFormat) }
    val timeText = valueMs?.let { timeFormat.format(java.util.Date(it)) }
    var pickDate by remember { mutableStateOf(false) }
    var pickTime by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(8.dp)

    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(
            Modifier.fillMaxWidth()
                .height(IntrinsicSize.Min)
                .clip(shape)
                .background(MaterialTheme.colorScheme.surfaceContainerHigh)
                .border(1.dp, MaterialTheme.colorScheme.outlineVariant, shape),
        ) {
            DateTimePart(dateText ?: "Today", "Date", dateText == null, Modifier.weight(1.4f).testTag("datetime-date")) { pickDate = true }
            VerticalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            DateTimePart(timeText ?: "Now", "Time", timeText == null, Modifier.weight(1f).testTag("datetime-time")) { pickTime = true }
        }
    }
    if (pickDate) {
        CremaDatePickerDialog(
            value = valueMs?.let { localDateOf(it).toString() }.orEmpty(),
            clearable = clearable && valueMs != null,
            minDate = null,
            maxDate = LocalDate.now().toString(),
            onPick = { iso ->
                val date = runCatching { LocalDate.parse(iso) }.getOrNull()
                val base = valueMs ?: System.currentTimeMillis()
                when {
                    // OK on the date already showing changes nothing.
                    date != null -> withLocalDate(base, date).takeIf { it != base }?.let(onValueChange)
                    clearable -> onValueChange(null)
                }
            },
            onDismiss = { pickDate = false },
        )
    }
    if (pickTime) {
        val base = valueMs ?: System.currentTimeMillis()
        val time = localTimeOf(base)
        val state = rememberTimePickerState(
            initialHour = time.hour,
            initialMinute = time.minute,
            is24Hour = android.text.format.DateFormat.is24HourFormat(context),
        )
        BasicAlertDialog(onDismissRequest = { pickTime = false }) {
            Surface(shape = MaterialTheme.shapes.extraLarge, color = MaterialTheme.colorScheme.surfaceContainerHigh) {
                Column(
                    Modifier.verticalScroll(rememberScrollState()).padding(24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    TimePicker(state = state)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                        TextButton(onClick = { pickTime = false }) { Text("Cancel") }
                        TextButton(onClick = {
                            // OK on the time already showing changes nothing.
                            withLocalTime(base, state.hour, state.minute).takeIf { it != base }?.let(onValueChange)
                            pickTime = false
                        }) { Text("OK") }
                    }
                }
            }
        }
    }
}

@Composable
private fun DateTimePart(text: String, role: String, placeholder: Boolean, modifier: Modifier, onClick: () -> Unit) {
    Box(
        modifier
            .fillMaxHeight()
            .clickable(onClickLabel = "Change ${role.lowercase()}", onClick = onClick)
            .semantics { contentDescription = "$role: $text" }
            .padding(horizontal = 10.dp, vertical = 11.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Text(
            text,
            style = MaterialTheme.typography.bodyMedium,
            color = if (placeholder) MaterialTheme.colorScheme.onSurface.copy(alpha = 0.4f) else MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            softWrap = false,
        )
    }
}

// ── Sort control — split pill: direction toggle | key dropdown ──────────────
// The PWA/proto sort affordance, reusable across the app. ONE bordered pill sized
// + shaped like the filter chips (32dp tall, full pill, 1dp outlineVariant),
// split by a hairline into:
//   • a direction toggle (↑ ascending / ↓ descending), and
//   • a key zone (current key + caret) that opens a bordered dropdown of keys.
// So the filter row reads as one cohesive set of chips + sort. Mirrors the web
// FavoritesStrip/ProfileLibrary sort split-button.
data class SortKey(val id: String, val label: String, val icon: String? = null)

@Composable
fun CremaSortControl(
    keys: List<SortKey>,
    selectedKey: String,
    descending: Boolean,
    onKeyChange: (String) -> Unit,
    onToggleDirection: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val current = keys.firstOrNull { it.id == selectedKey } ?: keys.first()
    var menuOpen by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(999.dp) // pill — sits beside the pill filter chips
    val hairline = MaterialTheme.colorScheme.outlineVariant
    Row(
        modifier
            .height(32.dp)
            .clip(shape)
            .border(BorderStroke(1.dp, hairline), shape),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Direction toggle — ↑ ascending / ↓ descending.
        Box(
            Modifier.fillMaxHeight().clip(shape).clickable(onClick = onToggleDirection)
                .padding(horizontal = 10.dp),
            contentAlignment = Alignment.Center,
        ) {
            PhIcon(
                if (descending) "arrow-down" else "arrow-up",
                sizeDp = 15,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Box(Modifier.width(1.dp).fillMaxHeight().background(hairline))
        // Key zone — current key + caret → bordered dropdown.
        Box {
            Row(
                Modifier.fillMaxHeight().clickable { menuOpen = true }
                    .padding(start = 12.dp, end = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                current.icon?.let { PhIcon(it, sizeDp = 14, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
                // onSurfaceVariant — the same off-white as its icons and the
                // outlined Import/Export pair (onSurface read as bright white).
                Text(current.label, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                PhIcon("caret-down", sizeDp = 13, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            CremaAnchoredPopup(expanded = menuOpen, onDismiss = { menuOpen = false }) {
                CremaMenuSurface(Modifier.widthIn(min = 172.dp, max = 240.dp)) {
                    keys.forEach { key ->
                        CremaMenuItem(
                            label = key.label,
                            onClick = { menuOpen = false; onKeyChange(key.id) },
                            leadingIcon = key.icon,
                            active = key.id == selectedKey,
                            showCheck = true,
                        )
                    }
                }
            }
        }
    }
}

// ── Filter dropdown — CremaSortControl's sibling for picking a FILTER value ──
// Same split-pill anatomy (icon zone · hairline · current value + caret →
// bordered dropdown), minus the direction toggle: the left half is a static
// glyph naming the dimension (e.g. calendar = date range). Replaces a row of
// mutually-exclusive filter pills when the choice is low-frequency.
@Composable
fun CremaFilterDropdown(
    icon: String,
    keys: List<SortKey>,
    selectedKey: String,
    onKeyChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    /** A shorter label for the closed pill (the menu rows keep the full one). */
    selectedLabel: String? = null,
) {
    val current = keys.firstOrNull { it.id == selectedKey } ?: keys.first()
    var menuOpen by remember { mutableStateOf(false) }
    CremaSplitPill(
        icon = icon,
        label = selectedLabel ?: current.label,
        onClick = { menuOpen = true },
        modifier = modifier,
    ) {
        CremaAnchoredPopup(expanded = menuOpen, onDismiss = { menuOpen = false }) {
            CremaMenuSurface(Modifier.widthIn(min = 172.dp, max = 240.dp)) {
                keys.forEach { key ->
                    CremaMenuItem(
                        label = key.label,
                        onClick = { menuOpen = false; onKeyChange(key.id) },
                        leadingIcon = key.icon,
                        active = key.id == selectedKey,
                        showCheck = true,
                    )
                }
            }
        }
    }
}

/**
 * [CremaFilterDropdown] for a filter that takes several values at once (the
 * History tags, #627): each row toggles, the menu stays open, and the first
 * row ([allLabel]) clears them all. The pill reads [allLabel], the one value,
 * or the first value and "+n".
 */
@Composable
fun CremaMultiFilterDropdown(
    icon: String,
    allLabel: String,
    options: List<String>,
    selected: List<String>,
    onChange: (List<String>) -> Unit,
    modifier: Modifier = Modifier,
) {
    var menuOpen by remember { mutableStateOf(false) }
    val label = when (selected.size) {
        0 -> allLabel
        1 -> selected.first()
        else -> "${selected.first()} +${selected.size - 1}"
    }
    // A selected value no shot carries any more stays listed, so it can be cleared.
    val rows = options + selected.filter { it !in options }
    CremaSplitPill(icon = icon, label = label, onClick = { menuOpen = true }, modifier = modifier) {
        CremaAnchoredPopup(expanded = menuOpen, onDismiss = { menuOpen = false }) {
            CremaMenuSurface(Modifier.widthIn(min = 172.dp, max = 240.dp)) {
                CremaMenuItem(
                    label = allLabel,
                    onClick = { menuOpen = false; onChange(emptyList()) },
                    active = selected.isEmpty(),
                    showCheck = true,
                )
                rows.forEach { value ->
                    val on = value in selected
                    CremaMenuItem(
                        label = value,
                        onClick = { onChange(if (on) selected - value else selected + value) },
                        active = on,
                        showCheck = true,
                    )
                }
            }
        }
    }
}

/**
 * The split pill's anatomy: a glyph naming the dimension, a hairline, then the
 * current value and caret, tapping which calls [onClick]. [menu] is composed
 * next to the value, for a dropdown anchored there.
 */
@Composable
fun CremaSplitPill(
    icon: String,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    menu: @Composable () -> Unit = {},
) {
    val shape = RoundedCornerShape(999.dp)
    val hairline = MaterialTheme.colorScheme.outlineVariant
    Row(
        modifier
            .height(32.dp)
            .clip(shape)
            .border(BorderStroke(1.dp, hairline), shape),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.fillMaxHeight().padding(horizontal = 10.dp), contentAlignment = Alignment.Center) {
            PhIcon(icon, sizeDp = 15, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Box(Modifier.width(1.dp).fillMaxHeight().background(hairline))
        Box {
            Row(
                Modifier.fillMaxHeight().clickable(onClick = onClick)
                    .padding(start = 12.dp, end = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    label,
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                PhIcon("caret-down", sizeDp = 13, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            menu()
        }
    }
}

// ── Pill button — CremaFilterDropdown's companion action ────────────────────
// The same anatomy as the filter / recipe / bean pills (32dp full pill,
// hairline outline, 15dp glyph, labelLarge in onSurfaceVariant), so an action
// sitting beside one of those pickers ("Edit recipe" next to the recipe
// picker) reads as one control family instead of a taller M3 button. The 32dp
// visual sits in a 48dp interactive slot; pass the same
// [Modifier.minimumInteractiveComponentSize] to a neighbouring
// CremaFilterDropdown so the two centre on one row.
@Composable
fun CremaPillButton(
    icon: String,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val shape = RoundedCornerShape(999.dp)
    Row(
        modifier
            .minimumInteractiveComponentSize()
            .height(32.dp)
            .clip(shape)
            .border(BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant), shape)
            .clickable(onClickLabel = label, role = androidx.compose.ui.semantics.Role.Button, onClick = onClick)
            .padding(start = 12.dp, end = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        PhIcon(icon, sizeDp = 15, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(
            label,
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
        )
    }
}

// ── Menu surface + item — the one polished popup-menu style ──────────────────
// The shared chrome for every Crema popup menu (sort dropdown, card overflow,
// and the Brew header pickers' option rows): a bordered surfaceContainerHigh
// card whose rows are individually rounded, with a copper-tinted ACTIVE row
// (the M3 "selected" container) + hover/press feedback, instead of flat text on
// a flat fill. Mirrors the web `.sortpill-menu` / `.sb-menu` (rounded rows,
// copper active wash). Pass the card a width via `modifier` (widthIn).
@Composable
fun CremaMenuSurface(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Surface(
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        tonalElevation = 0.dp,
        shadowElevation = 10.dp,
        contentColor = MaterialTheme.colorScheme.onSurface,
        modifier = modifier,
    ) {
        Column(Modifier.padding(6.dp), verticalArrangement = Arrangement.spacedBy(2.dp), content = content)
    }
}

// One menu row. `active` paints the copper "selected" wash + copper content (and,
// with `showCheck`, a trailing tick); `danger` paints the error color. Each row
// is its own rounded, ripple-clipped hit target (M3 min 48dp tall).
@Composable
fun CremaMenuItem(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    leadingIcon: String? = null,
    active: Boolean = false,
    danger: Boolean = false,
    showCheck: Boolean = false,
    enabled: Boolean = true,
) {
    val content = when {
        !enabled -> MaterialTheme.colorScheme.onSurface.copy(alpha = 0.38f)
        danger -> MaterialTheme.colorScheme.error
        active -> MaterialTheme.colorScheme.primary
        else -> MaterialTheme.colorScheme.onSurface
    }
    val rowShape = RoundedCornerShape(8.dp)
    Row(
        modifier
            .fillMaxWidth()
            .clip(rowShape)
            .background(if (active) MaterialTheme.colorScheme.primary.copy(alpha = 0.12f) else Color.Transparent)
            .clickable(enabled = enabled, onClick = onClick)
            .heightIn(min = 48.dp) // M3 min menu-item touch target
            .padding(horizontal = 12.dp, vertical = 9.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (leadingIcon != null) {
            PhIcon(leadingIcon, sizeDp = 18, tint = if (active || danger || !enabled) content else MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Text(label, color = content, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        if (showCheck && active) PhIcon("check", sizeDp = 16, tint = MaterialTheme.colorScheme.primary)
    }
}

/** A non-numeric chip after a stepper's presets: its glyph, what it means for
 *  accessibility, whether it's on, and its action. */
@Immutable
data class StepperExtraChip(val label: String, val description: String, val active: Boolean, val onClick: () -> Unit)

// ── Stepper — one −/value/+ control for every shell surface. ──────────────────
// The numeric core (step/min/max, 2-decimal snap, optional quick-select chips) is
// identical everywhere; only the *look* changes, captured by CremaStepperStyle.
// Presets (Telemetry / Boxed / BoxedDense / Bare / BareCompact) cover the brew &
// scale readouts, the profile editors, Quick Controls, and both settings shells,
// so a call site picks a named style instead of re-deriving pixels. This replaced
// eight hand-rolled copies (Edit/StepperBox/Qc/Set/P/Ed steppers + their buttons).

/** Filled box drawn behind the whole −/value/+ bar (boxed variants); None = bare. */
enum class StepperFill { None, High, Highest }

@Immutable
data class CremaStepperStyle(
    val tonalButtons: Boolean = false, // true ⇒ FilledTonalIconButton (telemetry); else circle Surface
    val box: StepperFill = StepperFill.None,
    val boxShape: Dp = 10.dp,
    val boxPadding: PaddingValues = PaddingValues(0.dp),
    val buttonSize: Dp = 34.dp, // ignored when tonalButtons
    val iconSize: Int = 14,
    val valueSize: TextUnit = 15.sp, // ignored when tonalButtons (uses readoutSm)
    val fillWidth: Boolean = false, // weight the value + SpaceBetween the buttons
    val spacedBy: Dp = 8.dp, // gap when NOT fillWidth
    val valueMinWidth: Dp = 0.dp, // floor for the bare value column
) {
    companion object {
        /** Brew / scale readouts — tonal buttons, big mono readout (default, unchanged). */
        val Telemetry = CremaStepperStyle(tonalButtons = true, spacedBy = 12.dp)
        /** Prominent boxed editor field — 30dp buttons, 18sp value (target tiles, Quick Controls). */
        val Boxed = CremaStepperStyle(box = StepperFill.High, boxShape = 10.dp, boxPadding = PaddingValues(horizontal = 6.dp, vertical = 5.dp), buttonSize = 30.dp, iconSize = 14, valueSize = 18.sp, fillWidth = true)
        /** Dense boxed editor field — 28dp buttons, 15sp value (profile segment rows). */
        val BoxedDense = CremaStepperStyle(box = StepperFill.Highest, boxShape = 8.dp, boxPadding = PaddingValues(horizontal = 2.dp, vertical = 3.dp), buttonSize = 26.dp, iconSize = 12, valueSize = 14.sp, fillWidth = true)
        /** Bare settings-row stepper — 36dp buttons, 16sp value (tablet settings). */
        val Bare = CremaStepperStyle(buttonSize = 36.dp, iconSize = 15, valueSize = 16.sp, spacedBy = 8.dp, valueMinWidth = 64.dp)
        /** Compact bare stepper — 34dp buttons, 15sp value (phone settings + editors). */
        val BareCompact = CremaStepperStyle(buttonSize = 34.dp, iconSize = 14, valueSize = 15.sp, spacedBy = 6.dp, valueMinWidth = 58.dp)
    }
}

/**
 * The decimals a stepper trims float error to after a step: 2 for a step on
 * the 0.01 grid (every stepper's step but a grind's), else 6, so a finer or
 * a thirds step (the Fellow Ode's 0.33333334, #488) lands on its value
 * instead of 4.33.
 */
internal fun stepperPlaces(step: Double): Int =
    if (kotlin.math.abs(step * 100 - kotlin.math.round(step * 100)) < 1e-6) 2 else 6

/**
 * The keyboard a tap-to-edit field opens: the decimal pad, or the full
 * keyboard where a thirds scale needs "4 1/3" (a space and a slash).
 */
internal fun editKeyboardType(fullKeyboard: Boolean): KeyboardType =
    if (fullKeyboard) KeyboardType.Text else KeyboardType.Decimal

/** [x] rounded to [places] decimals. */
internal fun roundTo(x: Double, places: Int): Double {
    val k = Math.pow(10.0, places.toDouble())
    return kotlin.math.round(x * k) / k
}

@Composable
fun CremaStepper(
    modifier: Modifier = Modifier,
    label: String? = null,
    value: Double,
    unit: String? = null,
    onChange: (Double) -> Unit,
    step: Double = 0.1,
    min: Double = 0.0,
    max: Double = 100.0,
    fmt: (Double) -> String = { fmt("%.1f",  it) },
    style: CremaStepperStyle = CremaStepperStyle.Telemetry,
    enabled: Boolean = true,
    header: (@Composable () -> Unit)? = null,
    chips: List<Double>? = null,
    compareSymbol: String? = null,
    onCompare: (() -> Unit)? = null,
    // A machine or session setting's gate (spec §7.6): locks the bar and chips
    // (the header stays live) and shows "—" for an unknown value.
    gate: RowGate = RowGate.Open,
    // A secondary line under the value, inside the bar (boxed styles): drawn
    // in the bar's padding, so the bar keeps its height (the hot-water card's
    // resolved amount or caveat).
    sub: (@Composable () -> Unit)? = null,
    // The chips' labels and which one is active, when they differ from the
    // value's (hot water's time chips while No limit is on).
    chipFmt: ((Double) -> String)? = null,
    chipActive: ((Double) -> Boolean)? = null,
    // One more chip after [chips] that isn't a number (hot water's No limit).
    extraChip: StepperExtraChip? = null,
    // The chip with a copper ring (the bag's saved grind, #488), if any.
    chipRing: ((Double) -> Boolean)? = null,
    // A typed value is kept as typed, outside [min]..[max] too (a grind, #488);
    // the steps still stay in range.
    clampTyped: Boolean = true,
    // No number to show (a grind not set, or one that isn't a plain number,
    // #488 round 2): its text shows instead of [value] and no unit, and the
    // first + or − goes to its start.
    blank: StepperBlank? = null,
    // Reads a typed value (null when it isn't a number): the field then takes
    // any text, starting from [fmt]'s, and a typed value is kept as read. The
    // grind reads "4⅓" and "4 1/3" through the core's grind_number (#488).
    parse: ((String) -> Double?)? = null,
    // The full keyboard for typing (a thirds scale's "4 1/3"); else the decimal pad.
    fullKeyboard: Boolean = false,
    // Takes typed text [parse] doesn't read as a number (Brew's text grind, #28).
    onText: ((String) -> Unit)? = null,
    // Each number typed goes to [onChange] as it's typed, before Done or focus
    // loss ([TapToEditValue]'s onTyping): shot detail's draft takes it at once,
    // so the leave guard sees it and a Save first keeps it (PR #1014 review 8).
    commitAsTyped: Boolean = false,
    // The value isn't the recipe's own, for this cup (#1494).
    changed: Boolean = false,
    // The value's name for a screen reader ("Change shot dose, 18 grams").
    valueLabel: String? = null,
    // The person starts to change the value: its field opened, or a step.
    onOpen: (() -> Unit)? = null,
    // Whose value this is, with [unit]: a half-typed number is dropped when either changes.
    editKey: Any? = null,
) {
    val chipLabel = gate.fmt(chipFmt ?: fmt)
    val fmtRaw = fmt
    val fmt = gate.fmt(fmt)
    val places = stepperPlaces(step)
    fun snap(x: Double) = roundTo(x, places).coerceIn(min, max)
    fun typed(x: Double) = when {
        clampTyped -> snap(x)
        parse != null -> x
        else -> roundTo(x, places)
    }
    val dec = { onOpen?.invoke(); onChange(blank?.start ?: snap(value - step)) }
    val inc = { onOpen?.invoke(); onChange(blank?.start ?: snap(value + step)) }
    val shown = blank?.text ?: fmt(value)
    val shownUnit = unit.takeIf { blank == null }
    val editValue = blank?.start ?: value

    // Telemetry keeps its exact original chrome (big tonal buttons, readoutSm).
    if (style.tonalButtons) {
        Column(modifier) {
            if (label != null) Eyebrow(label, Modifier.padding(bottom = 6.dp))
            Row(Modifier.gated(gate), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                FilledTonalIconButton(onClick = dec) { PhIcon("minus") }
                Row(verticalAlignment = Alignment.Bottom) {
                    TapToEditValue(
                        value = editValue,
                        min = min,
                        max = max,
                        onCommit = { onChange(typed(it)) },
                        clampTyped = clampTyped,
                        parse = parse,
                        editText = fmtRaw,
                        fullKeyboard = fullKeyboard,
                        initialText = blank?.editText,
                        onText = onText,
                        onTyping = if (commitAsTyped) { x: Double -> onChange(typed(x)) } else null,
                        commitUnchanged = blank != null,
                        editStyle = CremaTheme.readout.readoutSm,
                        enabled = enabled,
                        editKey = listOf(unit, editKey),
                    ) {
                        Text(shown, style = CremaTheme.readout.readoutSm, color = MaterialTheme.colorScheme.onSurface)
                    }
                    if (shownUnit != null) Text(" $shownUnit", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                FilledTonalIconButton(onClick = inc) { PhIcon("plus") }
            }
        }
        return
    }

    // Compact (boxed / bare): optional header (or eyebrow label) above the bar,
    // optional quick-select chips below. enabled greys the bar + chips while the
    // header stays lit — the Quick-Controls "target off" behaviour.
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        when {
            header != null -> header()
            label != null -> Eyebrow(label)
        }
        Column(Modifier.alpha(if (enabled) 1f else 0.4f).gated(gate), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            var barMod: Modifier = if (style.fillWidth) Modifier.fillMaxWidth() else Modifier
            if (style.box != StepperFill.None) {
                val fill = if (style.box == StepperFill.High) MaterialTheme.colorScheme.surfaceContainerHigh else MaterialTheme.colorScheme.surfaceContainerHighest
                barMod = barMod.clip(RoundedCornerShape(style.boxShape)).background(fill).padding(style.boxPadding)
            }
            Row(
                barMod,
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = if (style.fillWidth) Arrangement.SpaceBetween else Arrangement.spacedBy(style.spacedBy),
            ) {
                StepperCircleBtn("minus", style.buttonSize, style.iconSize, dec)
                val valueMod = when {
                    style.fillWidth -> Modifier.weight(1f)
                    style.valueMinWidth > 0.dp -> Modifier.widthIn(min = style.valueMinWidth)
                    else -> Modifier
                }
                Box(valueMod, contentAlignment = Alignment.Center) {
                Row(
                    if (sub != null) Modifier.offset(y = (-5).dp) else Modifier,
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.Bottom,
                ) {
                    if (compareSymbol != null) {
                        Text(
                            compareSymbol,
                            style = TextStyle(fontFamily = JetBrainsMono, fontSize = style.valueSize, fontWeight = FontWeight.Bold),
                            color = MaterialTheme.colorScheme.primary,
                            modifier = (onCompare?.let { Modifier.clip(RoundedCornerShape(4.dp)).clickable(onClick = it) } ?: Modifier).padding(end = 3.dp),
                        )
                    }
                    TapToEditValue(
                        value = editValue,
                        min = min,
                        max = max,
                        onCommit = { onChange(typed(it)) },
                        clampTyped = clampTyped,
                        parse = parse,
                        editText = fmtRaw,
                        fullKeyboard = fullKeyboard,
                        initialText = blank?.editText,
                        onText = onText,
                        onTyping = if (commitAsTyped) { x: Double -> onChange(typed(x)) } else null,
                        commitUnchanged = blank != null,
                        editStyle = TextStyle(fontFamily = JetBrainsMono, fontSize = style.valueSize),
                        enabled = enabled,
                        modifier = if (valueLabel != null) Modifier.semantics { contentDescription = valueLabel } else Modifier,
                        onOpen = onOpen,
                        editKey = listOf(unit, editKey),
                    ) {
                        CremaValueUnit(shown, shownUnit, valueSize = style.valueSize, changed = changed)
                    }
                }
                if (sub != null) Box(Modifier.align(Alignment.BottomCenter).offset(y = 7.dp)) { sub() }
                }
                StepperCircleBtn("plus", style.buttonSize, style.iconSize, inc)
            }
            if (chips != null) {
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    chips.forEach { c ->
                        StepperChip(chipLabel(c), chipActive?.invoke(c) ?: (blank == null && kotlin.math.abs(value - c) < 0.05), ringed = chipRing?.invoke(c) == true) { onChange(snap(c)) }
                    }
                    if (extraChip != null) {
                        StepperChip(
                            extraChip.label,
                            extraChip.active,
                            Modifier.semantics { contentDescription = extraChip.description },
                            onClick = extraChip.onClick,
                        )
                    }
                }
            }
        }
    }
}

/** A stepper with no number to show ([CremaStepper]'s `blank`): [text] in
 *  the value's place ("—", or a grind like "2.1.3"), and where the first + or
 *  − goes ([start], the middle of a grind scale on its step). [editText] is
 *  what typing starts from: a text grind as it is, null for "—" (the start's). */
data class StepperBlank(val text: String, val start: Double, val editText: String? = null)

// Small circular −/+ button (surfaceContainerHighest) used by every compact stepper.
@Composable
private fun StepperCircleBtn(icon: String, size: Dp, iconSize: Int, onClick: () -> Unit) {
    // Held, it repeats with acceleration (#488).
    Surface(shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHighest, modifier = Modifier.size(size).clip(CircleShape).repeatingPress(icon, onClick)) {
        Box(contentAlignment = Alignment.Center) { PhIcon(icon, sizeDp = iconSize) }
    }
}

// Quick-select value chip — copper fill when it matches the current value, faint
// hairline otherwise (Quick Controls .qchip).
@Composable
private fun RowScope.StepperChip(label: String, active: Boolean, modifier: Modifier = Modifier, ringed: Boolean = false, onClick: () -> Unit) {
    Box(
        modifier
            .weight(1f)
            .clip(RoundedCornerShape(8.dp))
            .then(if (active) Modifier.background(MaterialTheme.colorScheme.primary) else Modifier.border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = 0.12f), RoundedCornerShape(8.dp)))
            // The bag's saved value (#488): a copper ring, over the fill when it's also the value.
            .then(if (ringed) Modifier.border(1.5.dp, MaterialTheme.colorScheme.primary.copy(alpha = if (active) 0.55f else 1f), RoundedCornerShape(8.dp)).semantics { contentDescription = "$label, saved on the bag" } else Modifier)
            .clickable(onClick = onClick)
            .padding(vertical = 5.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall.copy(fontFamily = JetBrainsMono, fontSize = 10.sp),
            color = if (active) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.72f),
            maxLines = 1,
        )
    }
}

/*
 * NavigationRail — Crema's custom rail: a "C" wordmark at top, the six
 * destinations as M3 rail items (active-state pill retained; Devices splits into
 * Scale and Grinder when the rail is tall enough, see [railItems]), and DE1 + Scale
 * connection status pips pinned at the bottom. Tapping a pip triggers connect /
 * disconnect (onConnect("machine"|"scale")).
 */
data class RailItem(
    val id: String,
    val icon: String,
    val label: String,
    /** The Devices tab a split item opens (brew-modes spec §1); null elsewhere. */
    val devicesTab: String? = null,
)

private val cremaRailItems = listOf(
    RailItem("brew", "coffee", "Brew"),
    RailItem("profiles", "list-bullets", "Library"),
    RailItem("beans", "coffee-bean", "Beans"),
    RailItem("history", "chart-line", "History"),
    RailItem("scale", "scales", "Devices"),
    RailItem("settings", "gear-six", "Settings"),
)

/** Scale and Grinder, in place of Devices when the rail has room. */
private val devicesSplitItems = listOf(
    RailItem("scale", "scales", "Scale", devicesTab = "scale"),
    RailItem("scale", "funnel", "Grinder", devicesTab = "grinder"),
)

/**
 * The rail's items (brew-modes spec §1). With [split], Devices becomes Scale
 * and Grinder, each opening Devices on its tab; otherwise it stays one Devices
 * item, which opens the tab used last (`devicesTab` in the UI state).
 */
fun railItems(split: Boolean): List<RailItem> =
    cremaRailItems.flatMap { if (it.id == "scale" && split) devicesSplitItems else listOf(it) }

/**
 * Is [item] the page on show? A split item lights only while Devices shows its
 * own tab; the others match the [active] route, as the rail always has.
 */
fun railItemSelected(item: RailItem, active: String, devicesTab: String): Boolean =
    if (item.devicesTab != null) active == item.id && devicesTab == item.devicesTab else active == item.id

/** How densely the rail lays out: labelled items, or icons only. */
enum class RailDensity { Regular, Compact }

/** How the rail lays out: its density, and whether Devices splits into Scale and Grinder. */
data class RailLayout(val density: RailDensity, val split: Boolean)

/**
 * The height (dp) the labelled rail needs to show [items] and [pips] whole:
 * M3's 56dp items and the 48dp pips, both growing with their label at a larger
 * [fontScale], and the wordmark, padding and gaps around them. RailSplitTest
 * renders the rail at exactly the height each layout starts from.
 */
internal fun regularRailNeedsDp(items: Int, pips: Int, fontScale: Float = 1f): Float =
    RAIL_HEADROOM_DP + 94f + items * maxOf(56f, 40f + 16f * fontScale) + pips * (4f + maxOf(48f, 31f + 12f * fontScale))

/** The same for the icon-only rail: 48dp items, DE1 and Scale on one row, each further pip on its own. */
internal fun compactRailNeedsDp(items: Int, pips: Int, fontScale: Float = 1f): Float =
    RAIL_HEADROOM_DP + 8f + items * 48f + (pips - 1) * maxOf(48f, 31f + 12f * fontScale)

/** Spare height (dp), so rounding on an odd density can't clip the last item. */
private const val RAIL_HEADROOM_DP = 8f

/**
 * The roomiest layout that shows every item and all [pips] whole in a rail of
 * [heightDp]: labelled with Devices split, labelled, icons with the split, then
 * icons. A banner over the page, a short window and each further device's pip
 * all take from the same height. Shorter still, the icons scroll.
 */
fun railLayout(heightDp: Float, pips: Int, fontScale: Float = 1f): RailLayout {
    val whole = railItems(split = false).size
    val split = railItems(split = true).size
    return when {
        heightDp >= regularRailNeedsDp(split, pips, fontScale) -> RailLayout(RailDensity.Regular, split = true)
        heightDp >= regularRailNeedsDp(whole, pips, fontScale) -> RailLayout(RailDensity.Regular, split = false)
        else -> RailLayout(RailDensity.Compact, split = heightDp >= compactRailNeedsDp(split, pips, fontScale))
    }
}

/**
 * @param devicesTab the Devices tab on show or used last (`MainUiState.devicesTab`).
 * @param onOpenDevicesTab selects a Devices tab; a split Scale or Grinder item
 *   calls it before navigating to Devices.
 */
@Composable
fun CremaNavigationRail(
    active: String,
    onNav: (String) -> Unit,
    machineConnected: Boolean = true,
    scaleConnected: Boolean = true,
    onConnect: (String) -> Unit = {},
    devicesTab: String = "scale",
    onOpenDevicesTab: (String) -> Unit = {},
    /** The grinder's dot under Scale (`MainUiState.grinderRailDot`); null = none. */
    grinderDot: GrinderDot? = null,
    /** The milk probe's dot (`MainUiState.probeRailDot`); null = none. */
    probeDot: GrinderDot? = null,
    /** The dose scale's link: with it, the scale pips read BREW and DOSE
     *  (scale-page-redesign.md); null = the one Scale pip. */
    doseScaleConnected: Boolean? = null,
) {
    // Size by the rail's own measured height (not screenHeightDp) so split-screen,
    // freeform windows and a landscape phone all get the layout that fits.
    // The rail's edge is where a temporary message's strip starts.
    BoxWithConstraints(Modifier.fillMaxHeight().messageAnchor(MessageAnchorSlot.Rail)) {
        val bounded = constraints.hasBoundedHeight
        val pips = 2 + listOfNotNull(doseScaleConnected, grinderDot, probeDot).size
        val layout = if (bounded) {
            railLayout(maxHeight.value, pips, androidx.compose.ui.platform.LocalDensity.current.fontScale)
        } else {
            RailLayout(RailDensity.Regular, split = false)
        }
        val items = railItems(split = layout.split)
        val nav = RailNav(active, devicesTab) { item ->
            item.devicesTab?.let(onOpenDevicesTab)
            onNav(item.id)
        }
        when (layout.density) {
            RailDensity.Regular -> RegularRail(items, nav, machineConnected, scaleConnected, onConnect, grinderDot, doseScaleConnected, probeDot)
            RailDensity.Compact -> CompactRail(items, nav, machineConnected, scaleConnected, onConnect, grinderDot, doseScaleConnected, probeDot)
        }
    }
}

/** Changes on each press of the scale's own button (its seq), so the rail's
 *  scale dot pulses; provided at the activity root. Null = none yet. */
val LocalScaleButtonPulse = androidx.compose.runtime.compositionLocalOf<Long?> { null }

/** Which rail item is lit, and what a tap on one does. */
private class RailNav(val active: String, val devicesTab: String, val open: (RailItem) -> Unit) {
    fun selected(item: RailItem) = railItemSelected(item, active, devicesTab)
}

@Composable
private fun RegularRail(
    items: List<RailItem>,
    nav: RailNav,
    machineConnected: Boolean,
    scaleConnected: Boolean,
    onConnect: (String) -> Unit,
    grinderDot: GrinderDot? = null,
    doseScaleConnected: Boolean? = null,
    probeDot: GrinderDot? = null,
) {
    val containerColor = NavigationRailDefaults.ContainerColor
    NavigationRail(
        containerColor = containerColor,
        header = {
            // Brand "C" mark — the PWA favicon's Newsreader-500 glyph baked into a
            // vector (R.drawable.ic_crema_logo) so it's font-independent + identical
            // everywhere. Disc + off-centre serif C live in the drawable.
            Image(
                painter = painterResource(R.drawable.ic_crema_logo),
                contentDescription = "Crema",
                modifier = Modifier.padding(top = 12.dp).size(34.dp),
            )
        },
    ) {
        // [railLayout] picks this rail only where everything fits. Should the items
        // ever be taller than it reckons, they scroll behind a bottom fade and
        // never push the connection pips off the bottom edge.
        val scroll = rememberScrollState()
        Column(
            modifier = Modifier.weight(1f).railBottomFade(scroll, containerColor).verticalScroll(scroll),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Spacer(Modifier.height(8.dp))
            items.forEach { item ->
                NavigationRailItem(
                    selected = nav.selected(item),
                    onClick = { nav.open(item) },
                    icon = { PhIcon(item.icon, sizeDp = 24) },
                    label = { Text(item.label, style = MaterialTheme.typography.labelMedium) },
                    colors = NavigationRailItemDefaults.colors(
                        indicatorColor = MaterialTheme.colorScheme.secondaryContainer,
                        selectedIconColor = MaterialTheme.colorScheme.onSecondaryContainer,
                        selectedTextColor = MaterialTheme.colorScheme.onSurface,
                        unselectedIconColor = MaterialTheme.colorScheme.onSurfaceVariant,
                        unselectedTextColor = MaterialTheme.colorScheme.onSurfaceVariant,
                    ),
                )
            }
        }
        // Connection pips — pinned at the bottom, always visible.
        ConnectionPip("DE1", machineConnected) { onConnect("machine") }
        ConnectionPip(if (doseScaleConnected != null) "Brew" else "Scale", scaleConnected, pulse = LocalScaleButtonPulse.current) { onConnect("scale") }
        doseScaleConnected?.let { ConnectionPip("Dose", it) { onConnect("dose-scale") } }
        grinderDot?.let { LinkPip("Grinder", it, compact = false) { onConnect("grinder") } }
        probeDot?.let { LinkPip("Probe", it, compact = false) { onConnect("probe") } }
        Spacer(Modifier.height(12.dp))
    }
}

/*
 * Compact rail for short windows (a phone in landscape): no wordmark, icon-only
 * 48dp items (the label is the item's accessible name), and the two pips side by
 * side in one 48dp row, so the rail's content is 96dp wide. Where even this
 * doesn't fit ([compactRailNeedsDp]), the items scroll behind a bottom fade and
 * the pips stay put.
 */
@Composable
private fun CompactRail(
    items: List<RailItem>,
    nav: RailNav,
    machineConnected: Boolean,
    scaleConnected: Boolean,
    onConnect: (String) -> Unit,
    grinderDot: GrinderDot? = null,
    doseScaleConnected: Boolean? = null,
    probeDot: GrinderDot? = null,
) {
    val containerColor = NavigationRailDefaults.ContainerColor
    // No fixed width: the rail wraps its content (the 96dp pip row) plus any start
    // inset (a landscape phone's camera cutout), so both pips always fit.
    NavigationRail(containerColor = containerColor) {
        // One child, so the rail's own 4dp item spacing doesn't eat the budget.
        Column(Modifier.fillMaxHeight(), horizontalAlignment = Alignment.CenterHorizontally) {
            val scroll = rememberScrollState()
            Column(
                modifier = Modifier.weight(1f).railBottomFade(scroll, containerColor).verticalScroll(scroll),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                items.forEach { item ->
                    CompactRailItem(item, selected = nav.selected(item)) { nav.open(item) }
                }
            }
            Row(horizontalArrangement = Arrangement.Center) {
                ConnectionPip("DE1", machineConnected, compact = true) { onConnect("machine") }
                ConnectionPip(if (doseScaleConnected != null) "Brew" else "Scale", scaleConnected, compact = true, pulse = LocalScaleButtonPulse.current) { onConnect("scale") }
            }
            // The dose scale's pip on a row of its own, so the rail keeps its width.
            doseScaleConnected?.let { ConnectionPip("Dose", it, compact = true) { onConnect("dose-scale") } }
            // The grinder's dot goes on a row of its own, so the rail keeps its width.
            grinderDot?.let { LinkPip("Grinder", it, compact = true) { onConnect("grinder") } }
            probeDot?.let { LinkPip("Probe", it, compact = true) { onConnect("probe") } }
        }
    }
}

// Icon-only rail item: 64×48dp touch target (≥48dp), the M3 active pill (48×32)
// behind a 20dp icon, the label as the accessible name, Tab role + selected state.
@Composable
private fun CompactRailItem(item: RailItem, selected: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Box(
        Modifier
            .size(width = 64.dp, height = 48.dp)
            .clip(RoundedCornerShape(24.dp))
            .semantics(mergeDescendants = true) { contentDescription = item.label }
            .selectable(selected = selected, onClick = onClick, role = Role.Tab),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .size(width = 48.dp, height = 32.dp)
                .clip(CircleShape)
                .background(if (selected) scheme.secondaryContainer else Color.Transparent),
            contentAlignment = Alignment.Center,
        ) {
            PhIcon(
                item.icon,
                sizeDp = 20,
                tint = if (selected) scheme.onSecondaryContainer else scheme.onSurfaceVariant,
                contentDescription = null,
            )
        }
    }
}

// Bottom-edge fade over a scrolling rail column, drawn only while there's more
// below — the affordance that the column scrolls. Apply before verticalScroll so
// it draws in viewport coordinates.
private fun Modifier.railBottomFade(scroll: ScrollState, color: Color): Modifier = drawWithContent {
    drawContent()
    if (scroll.canScrollForward) {
        val h = 32.dp.toPx().coerceAtMost(size.height)
        drawRect(
            brush = Brush.verticalGradient(
                listOf(color.copy(alpha = 0f), color),
                startY = size.height - h,
                endY = size.height,
            ),
            topLeft = Offset(0f, size.height - h),
            size = Size(size.width, h),
        )
    }
}

/** The grinder's or the milk probe's rail dot: green connected, amber connecting or reconnecting, grey off. */
@Composable
private fun LinkPip(label: String, dot: GrinderDot, compact: Boolean, onClick: () -> Unit) =
    ConnectionPip(label, dot == GrinderDot.CONNECTED, compact = compact, connecting = dot == GrinderDot.CONNECTING, onClick = onClick)

// Rail connection status (proto .m3-rail-status): a 56dp-wide VERTICAL column —
// status dot ABOVE a 9sp uppercase label — that connects/disconnects on tap.
// Connected = green success dot inside a soft glow ring (proto box-shadow
// 0 0 0 2px success@30%). Disconnected = dim onSurface@20% dot with a small
// circular "connect" CTA badge pinned to the dot's top-right corner (proto
// .m3-rail-status-cta, shown via `:not(.is-connected)`); Android has no hover,
// so show-when-disconnected is the faithful mapping of that rule.
@Composable
private fun ConnectionPip(
    label: String,
    connected: Boolean,
    compact: Boolean = false,
    /** Coming up or coming back: an amber dot, no connect cue (the grinder only). */
    connecting: Boolean = false,
    /** Changes on each scale-button press: the dot pulses once (the scale only). */
    pulse: Long? = null,
    onClick: () -> Unit,
) {
    val tel = CremaTheme.telemetry
    // A scale-button press: one ring grows out of the dot and fades.
    val ring = remember { androidx.compose.animation.core.Animatable(1f) }
    LaunchedEffect(pulse) {
        if (pulse == null) return@LaunchedEffect
        ring.snapTo(0f)
        ring.animateTo(1f, androidx.compose.animation.core.tween(durationMillis = 700))
    }
    val interaction = remember { MutableInteractionSource() }
    val hovered by interaction.collectIsHoveredAsState()
    val pressed by interaction.collectIsPressedAsState()
    // CTA badges (proto .m3-rail-status-cta): a CONNECTED pip shows a copper check
    // on hover/press (Android maps hover→hover-or-press; tap = disconnect). A
    // DISCONNECTED pip shows a copper "bluetooth" connect cue at rest — Android has
    // no hover, so the proto's hover-only CTA maps to always-on, and that badge is
    // what tells you the grey dot is a tappable connect control.
    val showCheck = connected && (hovered || pressed)
    Column(
        modifier = Modifier
            .width(if (compact) 48.dp else 56.dp)
            .heightIn(min = 48.dp) // M3 min touch target — this pip is the connect/disconnect control
            .clip(RoundedCornerShape(8.dp))
            // Ripple feedback (the app default indication) so a tap visibly
            // registers. Was indication = null, which — with no disconnected CTA —
            // made the pip read as a dead status light rather than a button.
            .clickable(interactionSource = interaction, indication = LocalIndication.current, onClick = onClick)
            .padding(vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterVertically),
    ) {
        // The status dot is centered; the connect-confirm badge sits just to its
        // right (proto cta at right:8) — beside, not overlapping.
        Box(Modifier.fillMaxWidth().height(16.dp)) {
            Box(Modifier.align(Alignment.Center).size(14.dp), contentAlignment = Alignment.Center) {
                if (ring.value < 1f) {
                    val t = ring.value
                    Box(
                        Modifier.size(14.dp)
                            .graphicsLayer { scaleX = 1f + t * 1.4f; scaleY = 1f + t * 1.4f; alpha = 1f - t }
                            .clip(CircleShape)
                            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.45f)),
                    )
                }
                if (connected) {
                    Box(Modifier.size(13.dp).clip(CircleShape).background(tel.success.copy(alpha = 0.28f)))
                }
                Box(
                    Modifier.size(8.dp).clip(CircleShape)
                        .background(
                            when {
                                connected -> tel.success
                                connecting -> warningColor()
                                else -> MaterialTheme.colorScheme.onSurface.copy(alpha = 0.22f)
                            },
                        ),
                )
            }
            val cta = when {
                connecting -> null
                !connected -> "bluetooth" // tap-to-connect cue, always shown at rest
                showCheck -> "check" // connected + hover/press → tap-to-disconnect
                else -> null
            }
            if (cta != null) {
                Box(
                    Modifier.align(Alignment.CenterEnd).padding(end = if (compact) 2.dp else 6.dp).size(14.dp)
                        .clip(CircleShape).background(MaterialTheme.colorScheme.primary),
                    contentAlignment = Alignment.Center,
                ) {
                    PhIcon(cta, sizeDp = 9, tint = MaterialTheme.colorScheme.onPrimary)
                }
            }
        }
        Text(
            label.uppercase(),
            style = MaterialTheme.typography.labelSmall.copy(
                fontSize = 9.sp,
                lineHeight = 12.sp,
                fontWeight = FontWeight.Medium,
                letterSpacing = 0.4.sp,
            ),
            color = if (connected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * The app-wide search pill (web `.pp-search` / picker "Search …" input): a
 * magnifying-glass + borderless text field on a rounded surface. One
 * implementation for the Profiles / Beans / History command bars (40dp tall on
 * surfaceContainerHigh) and the Brew picker popups (compact 36dp, bordered on
 * surfaceContainerLowest so it reads inside the popup card).
 */
@Composable
fun CremaSearchPill(
    query: String,
    onQueryChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
) {
    val height = if (compact) 36.dp else 40.dp
    val iconSize = if (compact) 14 else 18
    val style = if (compact) {
        MaterialTheme.typography.bodyMedium.copy(fontSize = 13.sp)
    } else {
        MaterialTheme.typography.bodyMedium
    }
    // Full pill (matches the handset search field; was the PWA's squared 8dp).
    val pill = RoundedCornerShape(999.dp)
    Box(
        modifier
            .height(height)
            .clip(pill)
            .background(
                if (compact) MaterialTheme.colorScheme.surfaceContainerLowest
                else MaterialTheme.colorScheme.surfaceContainerHigh,
            )
            .then(
                if (compact) Modifier.border(1.dp, MaterialTheme.colorScheme.outlineVariant, pill)
                else Modifier,
            )
            .padding(horizontal = 14.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            PhIcon("magnifying-glass", sizeDp = iconSize, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                if (query.isEmpty()) {
                    Text(placeholder, style = style, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                }
                BasicTextField(
                    value = query,
                    onValueChange = onQueryChange,
                    singleLine = true,
                    textStyle = style.copy(color = MaterialTheme.colorScheme.onSurface),
                    cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                    modifier = Modifier.fillMaxWidth().fieldName(placeholder),
                )
            }
        }
    }
}

/** A control's name for accessibility services, when nothing on it keeps one: a placeholder goes with the first letter. */
fun Modifier.fieldName(name: String?): Modifier = if (name == null) this else semantics { contentDescription = name }

/** The yield dot's name on both layouts: what a tap does. */
fun yieldTargetLabel(on: Boolean): String =
    if (on) "Yield target on (tap to turn off until you pick another profile)" else "Yield target off (tap to turn on)"
