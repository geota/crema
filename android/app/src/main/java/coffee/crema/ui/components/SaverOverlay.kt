package coffee.crema.ui.components

import android.animation.ValueAnimator
import android.os.SystemClock
import android.view.Window
import androidx.compose.foundation.background
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import coffee.crema.core.SaverBeanLine
import coffee.crema.core.SaverFeedReading
import coffee.crema.core.SaverFrame
import coffee.crema.core.SaverFreshness
import coffee.crema.core.SaverHeadline
import coffee.crema.core.SaverLine
import coffee.crema.core.SaverTone
import coffee.crema.core.SaverWeatherIcon
import coffee.crema.core.SaverWeatherLine
import coffee.crema.saver.*
import coffee.crema.ui.MainUiState
import coffee.crema.ui.activeBag
import coffee.crema.ui.theme.FreshnessPalette
import coffee.crema.ui.theme.JetBrainsMono
import coffee.crema.ui.theme.Newsreader
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import java.util.Calendar

/** D1–D7 / X41: changes pixels and window brightness only. The existing
 *  dismiss callback owns wake; no changes to idle deadlines or machine holds. */
@Composable
internal fun SaverOverlay(
    controller: SaverController,
    ui: MainUiState,
    tankDepth: Flow<Float?>,
    lastActivity: StateFlow<Long>,
    window: Window,
    onWake: () -> Unit,
    /** Back on the saver: leave the app, the saver and the machine as they are. */
    onLeave: () -> Unit,
) {
    val library by controller.state.collectAsStateWithLifecycle()
    val activityAt by lastActivity.collectAsStateWithLifecycle()
    val tank by tankDepth.collectAsStateWithLifecycle(null)
    val p = library.prefs
    val enteredAt = remember { SystemClock.elapsedRealtime() }
    var wallMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    var elapsedMs by remember { mutableLongStateOf(enteredAt) }
    LaunchedEffect(Unit) {
        while (true) {
            wallMs = System.currentTimeMillis()
            elapsedMs = SystemClock.elapsedRealtime()
            delay(10_000)
        }
    }
    val minuteOfDay = remember(wallMs / 60_000) {
        Calendar.getInstance().apply { timeInMillis = wallMs }.let { it.get(Calendar.HOUR_OF_DAY) * 60 + it.get(Calendar.MINUTE) }
    }
    // The core's frame (#1088): night and long-idle dimming, corner swap,
    // drift and row rotation, as the web saver draws them.
    val frame = remember(minuteOfDay, wallMs / 60_000, elapsedMs, activityAt, p.nightOn, p.nightStart, p.nightEnd) {
        saverFrame(minuteOfDay, wallMs / 60_000, elapsedMs - activityAt, elapsedMs - enteredAt, p.nightOn, p.nightStart, p.nightEnd)
    }
    val forceClock = frame.dimClock
    val background = if (forceClock) SaverBackground.Clock else p.background
    val timeText = remember(wallMs / 60_000) { saverClockText(wallMs) }
    val snapshot = ui.saverSnapshot(tank)
    val machine = remember(snapshot, ui.timeToReady, p.machineOn) {
        if (p.machineOn) saverMachineLines(snapshot, ui.timeToReady) else emptyList()
    }
    val bag = ui.activeBag()
    val dose = ui.resolvedCup?.dose?.value
    val bean = remember(bag, dose, wallMs / 60_000, p.beansOn) {
        if (p.beansOn) saverBeanLine(bag, dose, wallMs) else null
    }
    val lastShot = remember(ui.lastShot, ui.weightUnit, p.lastShotOn) { if (p.lastShotOn) ui.lastShot?.saverText(ui.weightUnit) else null }
    val weather = remember(library.weather, p.weatherOn, p.weatherPlace, ui.tempUnit, wallMs / 60_000) {
        // The clock itself: `wallMs` can be 10 s behind a reading just fetched.
        if (p.weatherOn) saverWeatherLine(library.weather, p.weatherPlace, ui.tempUnit, System.currentTimeMillis()) else null
    }
    val readings = remember(library.headlines, p.headlinesOn, p.wikipediaOn, p.feeds) { library.shownReadings() }
    // Only while the saver is up, and never behind the dim clock.
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(controller, lifecycle, forceClock) {
        if (!forceClock) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { controller.keepFresh() }
    }
    var photoVisible by remember(background) { mutableStateOf(false) }
    val brightness = when {
        background == SaverBackground.Black || forceClock -> 0.05f
        background == SaverBackground.Photos && photoVisible -> p.brightness / 100f
        else -> null
    }
    SaverBrightness(window, brightness)
    // Back leaves the app (as at its root): it never dismisses the saver,
    // so it never wakes the machine.
    BackHandler(onBack = onLeave)
    Box(Modifier.fillMaxSize().background(Color.Black).saverTap(onWake)) {
        if (background == SaverBackground.Photos) {
            SaverPhotoBackground(controller, library, p.fit, p.everySeconds * 1000L, !ValueAnimator.areAnimatorsEnabled()) { hasPhoto ->
                SideEffect { photoVisible = hasPhoto }
                SaverCard(p, timeText, if (hasPhoto) SaverBackground.Photos else SaverBackground.Clock, !hasPhoto,
                    machine, weather, bean, lastShot, readings, frame)
            }
        } else {
            SaverCard(p, timeText, background, forceClock, machine, weather, bean, lastShot, readings, frame)
        }
    }
}

/**
 * The saver's dismiss: a tap only. A press that moves past the touch slop (a
 * swipe, the start of a system gesture the app still sees) or is cancelled
 * (a home, back or recents gesture the system takes, the app leaving) is
 * not one, so leaving the app never dismisses the saver or wakes the
 * machine. `clickable` counted any press that lifted inside the screen,
 * however far it moved, so a swipe over the full-screen saver was a tap.
 * TalkBack's click action dismisses it as before.
 */
internal fun Modifier.saverTap(onTap: () -> Unit): Modifier = this
    .semantics { onClick(label = "Dismiss screensaver") { onTap(); true } }
    .pointerInput(onTap) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val slop = viewConfiguration.touchSlop
            var moved = false
            while (true) {
                val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: return@awaitEachGesture
                if ((change.position - down.position).getDistance() > slop) moved = true
                if (!change.pressed) {
                    // A cancelled press lands as a consumed "up": not a tap.
                    if (!moved && !change.isConsumed) onTap()
                    return@awaitEachGesture
                }
            }
        }
    }

/** Restore precisely the prior activity brightness on dismissal or background.
 *  No window flags are changed. */
@Composable
private fun SaverBrightness(window: Window, brightness: Float?) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val requested by rememberUpdatedState(brightness)
    LaunchedEffect(window, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            val previous = window.attributes.screenBrightness
            try {
                snapshotFlow { requested }.collect { value ->
                    window.attributes = window.attributes.apply { screenBrightness = value ?: previous }
                }
            } finally {
                window.attributes = window.attributes.apply { screenBrightness = previous }
            }
        }
    }
}

@Composable
private fun SaverCard(
    prefs: SaverPrefs,
    timeText: String,
    background: SaverBackground,
    forceClock: Boolean,
    machine: List<SaverLine>,
    weather: SaverWeatherLine?,
    bean: SaverBeanLine?,
    lastShot: String?,
    readings: List<SaverFeedReading>,
    frame: SaverFrame,
) {
    val clock = background == SaverBackground.Clock
    val photo = background == SaverBackground.Photos
    val dx = frame.driftX.dp
    val dy = frame.driftY.dp
    val corner = if (frame.swapCorner) opposite(prefs.corner) else prefs.corner
    val alignment = if (clock) Alignment.Center else when (corner) {
        SaverCorner.BottomLeft -> Alignment.BottomStart
        SaverCorner.BottomRight -> Alignment.BottomEnd
        SaverCorner.TopLeft -> Alignment.TopStart
        SaverCorner.TopRight -> Alignment.TopEnd
    }
    val textColor = if (photo) Color(0xFFEDE6DD) else Color(0xFF8A8A8A)
    val optional = listOfNotNull(
        weather?.let { CardRow(it.text, icon = it.icon) },
        bean?.let { line -> listOfNotNull(line.text.takeIf { it.isNotBlank() }, line.shotsLeft).joinToString(" · ").let { CardRow(it, freshness = line.freshness) } },
        lastShot?.let { CardRow(it) },
    )
    val room = (3 - machine.size).coerceAtLeast(0)
    val extras = if (optional.size <= room) optional else List(room) { i -> optional[((frame.rotation + i) % optional.size).toInt()] }
    val fontScale = LocalDensity.current.fontScale
    BoxWithConstraints(Modifier.fillMaxSize().padding(24.dp), contentAlignment = alignment) {
        // As many headlines as fit under the other rows, with two lines each.
        val others = (if (clock) 80 else 60) + 28 * (machine.take(3).size + extras.size) + (if (weather != null) 22 else 0) + 7
        val fit = ((maxHeight.value - (if (photo) 32 else 0) - others * fontScale) / (HEADLINE_DP * fontScale)).toInt()
        val count = prefs.headlinesAtOnce.coerceAtMost(fit)
        val headlines = remember(readings, frame.rotation, count, timeText) {
            saverHeadlines(readings, System.currentTimeMillis(), frame.rotation.toLong(), count)
        }
        Column(horizontalAlignment = if (clock) Alignment.CenterHorizontally else Alignment.Start,
            modifier = Modifier.offset(dx, dy).then(if (photo) Modifier.background(Color(0xB8000000), RoundedCornerShape(16.dp)).padding(16.dp) else Modifier)) {
            if (prefs.clockOn || forceClock) Text(timeText, style = TextStyle(fontFamily = JetBrainsMono, fontWeight = FontWeight.Medium,
                fontSize = if (clock) 64.sp else 48.sp, letterSpacing = (-1).sp, fontFeatureSettings = "tnum"), color = textColor)
            machine.take(3).forEach { line ->
                SaverCardText(line.text, when (line.tone) {
                    SaverTone.Normal -> textColor
                    SaverTone.Warm -> if (photo) Color(0xFFDBA764) else Color(0xFF8A6A3E)
                    SaverTone.Warning -> Color(0xFFC58B8B)
                })
            }
            extras.forEach { (text, freshness, icon) -> SaverCardText(text, icon = icon, color = if (photo) when (freshness) {
                SaverFreshness.Best -> FreshnessPalette.Best
                SaverFreshness.Ok -> FreshnessPalette.Ok
                SaverFreshness.Bad -> FreshnessPalette.Bad
                SaverFreshness.Frozen -> FreshnessPalette.Frozen
                SaverFreshness.Unknown -> FreshnessPalette.Unknown
                null -> textColor
            } else Color(0xFF6E6E6E)) }
            val source = if (photo) Color(0xFFA89F93) else Color(0xFF6E6E6E)
            headlines.forEachIndexed { i, it -> HeadlineText(it, textColor, source, centred = clock, ruled = i == 0) }
            // CC BY 4.0 asks for the credit wherever the data shows.
            weather?.let { SaverCardText(it.credit, Color(0xFF6E6E6E).takeUnless { photo } ?: textColor, size = 11) }
        }
    }
}

/** One of the card's optional rows. */
private data class CardRow(val text: String, val freshness: SaverFreshness? = null, val icon: SaverWeatherIcon? = null)

@Composable private fun SaverCardText(text: String, color: Color, icon: SaverWeatherIcon? = null, size: Int = 15) {
    Row(Modifier.padding(top = 7.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        icon?.let { PhIcon(weatherGlyph(it), tint = color, sizeDp = 16, contentDescription = null) }
        Text(text, style = TextStyle(fontFamily = JetBrainsMono, fontSize = size.sp), color = color)
    }
}

/** A two-line headline with its source, in dp at the normal font size. */
private const val HEADLINE_DP = 74

@Composable private fun HeadlineText(headline: SaverHeadline, color: Color, sourceColor: Color, centred: Boolean, ruled: Boolean) {
    val align = if (centred) TextAlign.Center else TextAlign.Start
    // A thin line sets the first apart from the rows above.
    val rule = Modifier.drawBehind {
        if (ruled) drawLine(sourceColor.copy(alpha = 0.35f), Offset(0f, 0f), Offset(size.width, 0f), 1.dp.toPx())
    }
    Column(Modifier.padding(top = 9.dp).widthIn(max = 560.dp).then(rule).padding(top = if (ruled) 7.dp else 0.dp), horizontalAlignment = if (centred) Alignment.CenterHorizontally else Alignment.Start) {
        Text(headline.text, style = TextStyle(fontFamily = Newsreader, fontSize = 17.sp, lineHeight = 23.sp), color = color, textAlign = align,
            maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(headline.source, style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.sp), color = sourceColor, textAlign = align,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

private fun weatherGlyph(icon: SaverWeatherIcon): String = when (icon) {
    SaverWeatherIcon.Sun -> "sun"
    SaverWeatherIcon.Moon -> "moon"
    SaverWeatherIcon.CloudSun -> "cloud-sun"
    SaverWeatherIcon.CloudMoon -> "cloud-moon"
    SaverWeatherIcon.Cloud -> "cloud"
    SaverWeatherIcon.Fog -> "cloud-fog"
    SaverWeatherIcon.Rain -> "cloud-rain"
    SaverWeatherIcon.Snow -> "cloud-snow"
    SaverWeatherIcon.Thunder -> "cloud-lightning"
}

private fun opposite(corner: SaverCorner): SaverCorner = when (corner) {
    SaverCorner.BottomLeft -> SaverCorner.TopRight
    SaverCorner.BottomRight -> SaverCorner.TopLeft
    SaverCorner.TopLeft -> SaverCorner.BottomRight
    SaverCorner.TopRight -> SaverCorner.BottomLeft
}
