package coffee.crema.saver

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import coffee.crema.core.SaverPlace
import coffee.crema.persist.StoreLock
import coffee.crema.ui.MainUiState
import coffee.crema.ui.VmHarness
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.SaverOverlay
import coffee.crema.ui.components.SaverSettingsRows
import coffee.crema.ui.components.WeatherPlaceSearch
import coffee.crema.ui.theme.CremaTheme
import io.ktor.http.HttpHeaders
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.withLock
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.io.IOException
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Weather on the saver (#830), against a fake Open-Meteo: no test reaches the real one. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w390dp-h844dp-port")
class SaverWeatherTest : SaverFetchHarness() {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val file get() = File(app.noBackupFilesDir, "saver/weather.json")
    private val lisbon = SaverPlace("Lisbon", "Lisbon, Portugal", 38.72, -9.14)
    private val porto = SaverPlace("Porto", "Porto, Portugal", 41.15, -8.61)

    init { reply = { _ -> ok(forecast(14)) } }
    private fun forecast(temp: Int) =
        """{"current":{"temperature_2m":$temp,"weather_code":61,"is_day":1},"daily":{"temperature_2m_max":[17],"temperature_2m_min":[9]}}"""
    private val source = SaverWeatherSource(http)

    private fun controller() = controller { SaverController(app, scope, source, now = ::now) { error(it) } }

    private fun SaverController.line(at: Long = now()) =
        state.value.let { saverWeatherLine(it.weather, it.prefs.weatherPlace, "C", at)?.text }

    @Test fun `nothing is asked while weather is off or has no place`() {
        val c = controller()
        scope.launch { c.keepFresh() }
        settle()
        c.edit { update { it.copy(weatherOn = true) } }
        assertFalse(c.state.value.prefs.weatherOn, "on needs a place")
        settle()
        assertEquals(0, requests.size)

        c.edit { chooseWeatherPlace(lisbon) }
        until("first reading") { c.state.value.weather != null }
        assertEquals(1, requests.size)
        c.edit { update { it.copy(weatherOn = false) } }
        time.advanceTimeBy(minutes(120))
        settle()
        assertEquals(1, requests.size, "off stops the refresh")
    }

    @Test fun `it asks once every 30 min, with the rounded position and no more`() {
        val c = controller()
        c.edit { chooseWeatherPlace(lisbon.copy(latitude = 38.71667, longitude = -9.13933)) }
        val saver = scope.launch { c.keepFresh() }
        until("first reading") { c.state.value.weather != null }
        assertEquals("14° light rain · 17° / 9°", c.line())
        val request = requests.single()
        assertEquals("api.open-meteo.com", request.url.host)
        assertEquals("38.72", request.url.parameters["latitude"])
        assertEquals("-9.14", request.url.parameters["longitude"])
        assertEquals(setOf("latitude", "longitude", "current", "daily", "forecast_days", "timezone"), request.url.parameters.names())
        assertEquals("auto", request.url.parameters["timezone"])
        assertEquals("crema-app", request.headers[HttpHeaders.UserAgent])

        // The saver goes and comes back within the 30 min.
        saver.cancel()
        scope.launch { c.keepFresh() }
        time.advanceTimeBy(minutes(30) - 1)
        settle()
        assertEquals(1, requests.size)
        reply = { ok(forecast(15)) }
        time.advanceTimeBy(1)
        until("refresh") { c.line()?.startsWith("15°") == true }
        assertEquals(2, requests.size)
    }

    @Test fun `with no network the last value stays for 3 h with its time, then goes`() {
        val c = controller()
        c.edit { chooseWeatherPlace(lisbon) }
        scope.launch { c.keepFresh() }
        until("first reading") { c.state.value.weather != null }
        val readAt = c.state.value.weather!!.atUnixMs
        reply = { throw IOException("no network") }
        time.advanceTimeBy(minutes(30))
        // One fetch is three attempts (the shared retry policy).
        until("failed refresh") { requests.size == 4 }
        settle()
        assertEquals("14° · ${saverClockText(readAt)}", c.line(readAt + minutes(180)))
        assertNull(c.line(readAt + minutes(180) + 1))

        reply = { ok(forecast(16)) }
        time.advanceTimeBy(minutes(5))
        until("recovered") { c.line()?.startsWith("16°") == true }
    }

    @Test fun `a malformed or huge reply changes nothing`() {
        val c = controller()
        c.edit { chooseWeatherPlace(lisbon) }
        scope.launch { c.keepFresh() }
        until("first reading") { c.state.value.weather != null }
        val kept = c.state.value.weather
        var asked = 1
        for (bad in listOf("<html>not here</html>", "{}", forecast(20) + " ".repeat(300 * 1024))) {
            reply = { ok(bad) }
            time.advanceTimeBy(minutes(30))
            until("asked") { requests.size > asked }
            settle()
            asked = requests.size
            assertEquals(kept, c.state.value.weather)
        }
    }

    @Test fun `the place and its reading stay on this device, and go with the place or an erase`() {
        val c = controller()
        c.edit { chooseWeatherPlace(lisbon) }
        val saver = scope.launch { c.keepFresh() }
        until("written") { file.isFile && c.state.value.weather != null }
        saver.cancel()
        assertFalse(File(app.filesDir, "saver").exists(), "only in the no-backup folder")
        val restarted = controller()
        assertEquals(lisbon, restarted.state.value.prefs.weatherPlace)
        assertEquals("14° light rain · 17° / 9°", restarted.line())
        assertEquals(1, requests.size)

        restarted.edit { chooseWeatherPlace(porto) }
        assertFalse(file.exists(), "the old place's reading goes with it")
        assertNull(restarted.line())
        restarted.edit { forgetWeatherPlace() }
        assertNull(restarted.state.value.prefs.weatherPlace)
        assertFalse(restarted.state.value.prefs.weatherOn)

        file.writeText("synthetic reading")
        restarted.beginErase()
        val failed = runBlocking { StoreLock.mutex.withLock { restarted.eraseLocked() } }
        assertEquals(emptyList(), failed)
        assertFalse(file.exists())
    }

    @Test fun `a reading that lands after its place was removed is dropped`() {
        val c = controller()
        c.edit { chooseWeatherPlace(lisbon) }
        val gate = java.util.concurrent.CountDownLatch(1)
        reply = { gate.await(); ok(forecast(14)) }
        scope.launch { c.keepFresh() }
        until("asked") { requests.size == 1 }
        c.edit { forgetWeatherPlace() }
        gate.countDown()
        settle()
        assertNull(c.state.value.weather)
        assertFalse(file.exists())
    }

    @Test fun `searching for a place, using it, and removing it`() {
        val c = SaverController(app, uiScope, source) { error(it) }
        // The sheet's content without its dialog: a text field in a dialog
        // never goes idle under Robolectric.
        var closed = 0
        compose.setContent {
            CremaTheme { Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                val library by c.state.collectAsState()
                WeatherPlaceSearch(c, library.prefs.weatherPlace, enabled = true) { closed++ }
                SaverSettingsRows(c, CremaStepperStyle.BareCompact)
            } }
        }
        VmHarness.idleUntil("saver loaded") { c.state.value.ready && !c.state.value.busy }
        compose.waitForIdle()

        fun search() {
            val asked = requests.size
            compose.onNodeWithText("Search").performScrollTo().performClick()
            VmHarness.idleUntil("searched") { requests.size > asked }
        }
        fun shown(text: String) = VmHarness.idleUntil(text) {
            compose.waitForIdle(); compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNode(hasSetTextAction()).performScrollTo().performTextInput("Lisbon")
        reply = { throw IOException("no network") }
        search()
        shown("Couldn’t reach Open-Meteo. Check the connection and try again.")
        reply = { ok("{}") }
        search()
        shown("No place found with that name.")
        reply = { ok("""{"results":[{"name":"Lisbon","latitude":38.71667,"longitude":-9.13933,"country":"Portugal"}]}""") }
        search()
        shown("Lisbon, Portugal")
        assertEquals("geocoding-api.open-meteo.com", requests.last().url.host)
        compose.onNodeWithText("38.72, −9.14 · stored rounded to about 1 km").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Use").performScrollTo().performClick()
        VmHarness.idleUntil("place saved") { c.state.value.prefs.weatherOn && !c.state.value.busy }
        assertEquals(lisbon, c.state.value.prefs.weatherPlace)
        shown("Weather · Lisbon")
        assertTrue(requests.none { it.url.host == "api.open-meteo.com" }, "no forecast until the saver is up")

        shown("Now: Lisbon, Portugal")
        compose.onNodeWithText("Remove").performScrollTo().performClick()
        VmHarness.idleUntil("place removed") { c.state.value.prefs.weatherPlace == null && !c.state.value.busy }
        assertEquals(2, closed)
    }

    private fun overlay(night: Boolean): SaverController {
        val c = SaverController(app, uiScope, source) { error(it) }
        VmHarness.idleUntil("saver loaded") { c.state.value.ready && !c.state.value.busy }
        c.chooseWeatherPlace(lisbon)
        VmHarness.idleUntil("place saved") { !c.state.value.busy }
        // All day or never, whatever the time the test runs.
        val minute = java.util.Calendar.getInstance().let { it.get(java.util.Calendar.HOUR_OF_DAY) * 60 + it.get(java.util.Calendar.MINUTE) }
        c.update { it.copy(nightOn = night, nightStart = (minute + 1380) % 1440, nightEnd = (minute + 60) % 1440) }
        VmHarness.idleUntil("night saved") { !c.state.value.busy }
        compose.setContent {
            CremaTheme {
                SaverOverlay(c, MainUiState(), flowOf(null), MutableStateFlow(android.os.SystemClock.elapsedRealtime()),
                    compose.activity.window, onWake = {}, onLeave = {})
            }
        }
        return c
    }

    @Test fun `the saver fetches and shows the row with its credit`() {
        val c = overlay(night = false)
        VmHarness.idleUntil("reading") { c.state.value.weather != null }
        compose.waitForIdle()
        compose.onNodeWithText("14° light rain · 17° / 9°").assertIsDisplayed()
        compose.onNodeWithText("weather: Open-Meteo.com").assertIsDisplayed()
        assertNotNull(requests.singleOrNull())
    }

    @Test fun `the dim night clock asks for nothing`() {
        overlay(night = true)
        repeat(20) { compose.waitForIdle(); VmHarness.idle(); Thread.sleep(10) } // sleep-ok: as settle()
        assertEquals(0, requests.size)
    }
}
