package coffee.crema.saver

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.unit.dp
import coffee.crema.core.SaverFeedItem
import coffee.crema.core.SaverFeedProblem
import coffee.crema.core.SaverFeedReading
import coffee.crema.core.SaverPlace
import coffee.crema.core.SaverWeather
import coffee.crema.core.saverWikipediaKey
import coffee.crema.persist.StoreLock
import coffee.crema.ui.MainUiState
import coffee.crema.ui.VmHarness
import coffee.crema.ui.components.AddFeedForm
import coffee.crema.ui.components.RecentHeadlines
import coffee.crema.ui.components.SaverHeadlineRows
import coffee.crema.ui.components.SaverOverlay
import coffee.crema.ui.theme.CremaTheme
import io.ktor.client.engine.mock.respond
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.http.headersOf
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.Json
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog
import java.io.File
import java.io.IOException
import javax.net.ssl.SSLHandshakeException
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertTrue

/** Feeds on the saver (#830), against a fake web. The replies' own rules are the core's tests. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w390dp-h844dp-port")
class SaverFeedsTest : SaverFetchHarness() {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val wikipedia = "api.wikimedia.org"
    private val notes = "feeds.example.org"
    private val file get() = File(app.noBackupFilesDir, "saver/feeds.json")
    private val secret = "synthetic-secret-token"
    private fun rss(vararg titles: String) =
        "<rss><channel><title>Coffee notes</title>${titles.joinToString("") { "<item><title>$it</title></item>" }}</channel></rss>"

    init {
        reply = { request -> ok(if (request.url.host == wikipedia) """{"news":[{"story":"A <b>bridge</b> opens."}]}""" else rss("One", "Two")) }
    }

    private fun SaverFeedReading?.titles() = this?.items?.map { it.title }
    private fun source() = SaverFeedSource(http)
    private fun controller() = controller { SaverController(app, scope, SaverWeatherSource(http), source(), ::now) { error(it) } }

    private fun SaverController.check(link: String): SaverFeedCheck {
        var result: SaverFeedCheck? = null
        scope.launch { result = checkFeed(link) }
        until("checked") { result != null }
        return result!!
    }

    private fun SaverController.add(link: String) = edit { addFeed(assertIs<SaverFeedCheck.Found>(check(link))) }
    private fun SaverController.refusal(link: String) = assertIs<SaverFeedCheck.Refused>(check(link)).why

    @Test fun `off asks for nothing, on reads each source every 30 min`() {
        val c = controller()
        c.add("https://$notes/a.xml")
        assertEquals(1, requests.size, "the check")
        scope.launch { c.keepFresh() }
        time.advanceTimeBy(minutes(60))
        settle()
        assertEquals(1, requests.size, "off")

        c.edit { update { it.copy(headlinesOn = true) } }
        // Asked and stored: the next refresh counts from the stored time.
        fun bothStored() = c.state.value.headlines.values.count { it.atUnixMs == now() } == 2
        until("both read") { requests.size == 3 && bothStored() }
        assertEquals(setOf(wikipedia, notes), requests.drop(1).map { it.url.host }.toSet())
        time.advanceTimeBy(minutes(30) - 1)
        settle()
        assertEquals(3, requests.size)
        time.advanceTimeBy(1)
        until("both again") { requests.size == 5 && bothStored() }

        c.edit { update { it.copy(wikipediaOn = false) } }
        time.advanceTimeBy(minutes(30))
        until("one again") { requests.size == 6 }
        settle()
        assertEquals(notes, requests.last().url.host)
        assertEquals(6, requests.size)
        assertEquals(listOf("Coffee notes · your feed"), c.state.value.shownReadings().map { it.source })
    }

    @Test fun `a host learns the app's name and nothing kept from before`() {
        val plain = reply
        reply = { respond(rss("One"), HttpStatusCode.OK, headersOf(HttpHeaders.SetCookie, "id=1; Path=/")) }
        val c = controller()
        c.add("https://$notes/a.xml")
        c.check("https://$notes/b.xml")
        for (request in requests) {
            assertEquals("crema-app", request.headers[HttpHeaders.UserAgent])
            assertEquals(emptySet(), request.headers.names() - setOf(HttpHeaders.UserAgent, HttpHeaders.Accept, HttpHeaders.AcceptCharset))
        }
        reply = plain
        c.edit { update { it.copy(headlinesOn = true) } }
        scope.launch { c.keepFresh() }
        until("Wikipedia") { requests.any { it.url.host == wikipedia } }
        assertEquals("crema-app", requests.first { it.url.host == wikipedia }.headers["Api-User-Agent"])
    }

    @Test fun `https only, redirects included`() {
        val c = controller()
        // To a page on the home network: never asked for.
        reply = { respond("", HttpStatusCode.Found, headersOf(HttpHeaders.Location, "http://192.168.1.1/reboot")) }
        val httpOnly = "This feed only works over http. Crema reads feeds over https only."
        assertEquals(httpOnly, c.refusal("https://$notes/a.xml"))
        assertEquals(listOf(notes), requests.map { it.url.host })

        reply = { throw SSLHandshakeException("synthetic") }
        assertEquals(httpOnly, c.refusal("http://$notes/a.xml"))
        assertEquals("Couldn’t reach it. Check the link and the connection.", c.refusal("https://$notes/a.xml"))
        assertTrue(requests.all { it.url.protocol.name == "https" })

        reply = { request ->
            if (request.url.host == notes) respond("", HttpStatusCode.MovedPermanently, headersOf(HttpHeaders.Location, "https://new.example.org/a.xml"))
            else ok(rss("One"))
        }
        assertIs<SaverFeedCheck.Found>(c.check("http://$notes/a.xml"))
    }

    @Test fun `each bad reply has its own words`() {
        val c = controller()
        val link = "https://$notes/a.xml"
        reply = { ok("<html><title>Hi</title></html>") }
        assertEquals("That page isn’t an RSS, Atom or JSON feed. Look for a “feed” or “RSS” link on the site.", c.refusal(link))
        // Two-byte letters from an even and an odd start: one cut falls inside a letter.
        for (pad in listOf("", " ")) {
            reply = { ok(rss("One") + pad + "é".repeat(1024 * 1024)) }
            assertEquals("This feed is too large (over 1 MB).", c.refusal(link))
        }
        reply = { respond(rss("Café").toByteArray(Charsets.ISO_8859_1), HttpStatusCode.OK) }
        assertEquals("Crema can’t read this feed’s text format. It reads UTF-8 only.", c.refusal(link))
        reply = { respond("", HttpStatusCode.NotFound) }
        assertEquals("Couldn’t reach it. Check the link and the connection.", c.refusal(link))
        val asked = requests.size
        assertEquals("Crema doesn’t read links with a user name or password in them.", c.refusal("https://a:b@$notes/"))
        assertEquals("That isn’t a web link.", c.refusal("coffee news"))
        assertEquals(asked, requests.size)
    }

    @Test fun `one failing feed keeps its headlines and leaves the others alone`() {
        val c = controller()
        c.add("https://$notes/a.xml")
        c.add("https://other.example.org/b.xml")
        assertEquals("You already have this feed.", c.refusal("http://$notes/a.xml"))
        c.edit { update { it.copy(headlinesOn = true, wikipediaOn = false) } }
        val (first, second) = c.state.value.prefs.feeds
        scope.launch { c.keepFresh() }
        reply = { request -> if (request.url.host == notes) throw IOException("synthetic") else ok(rss("Three")) }
        time.advanceTimeBy(minutes(30))
        until("both tried") { c.state.value.feedProblems.isNotEmpty() && c.state.value.headlines[second.key].titles() == listOf("Three") }
        assertEquals(mapOf(first.key to SaverFeedProblem.Unreachable), c.state.value.feedProblems)
        assertEquals(listOf("One", "Two"), c.state.value.headlines[first.key].titles())

        reply = { ok(rss("Four")) }
        time.advanceTimeBy(minutes(5))
        until("recovered") { c.state.value.headlines[first.key].titles() == listOf("Four") }
        assertEquals(emptyMap(), c.state.value.feedProblems)
    }

    @Test fun `a failing source is asked once in 5 min, however often the saver comes back`() {
        val c = controller()
        c.add("https://$notes/a.xml")
        c.edit { update { it.copy(headlinesOn = true, weatherOn = true, weatherPlace = SaverPlace("Lisbon", "Lisbon, Portugal", 38.72, -9.14)) } }
        requests.clear()
        time.advanceTimeBy(minutes(30))
        reply = { respond("", HttpStatusCode.ServiceUnavailable) }
        fun asked() = requests.groupingBy { it.url.host }.eachCount()
        val forecast = "api.open-meteo.com"
        var up = scope.launch { c.keepFresh() }
        until("each asked") { asked().size == 3 && c.state.value.feedProblems.size == 2 }
        repeat(3) {
            up.cancel()
            time.advanceTimeBy(minutes(1))
            up = scope.launch { c.keepFresh() }
            settle()
        }
        assertEquals(mapOf(wikipedia to 1, notes to 1, forecast to 1), asked())
        // Another place, and a feed switched on now, are read at once.
        c.edit { chooseWeatherPlace(SaverPlace("Oslo", "Oslo, Norway", 59.91, 10.75)) }
        until("the new place") { asked()[forecast] == 2 }
        time.advanceTimeBy(minutes(2))
        until("the 5 min are up") { asked()[wikipedia] == 2 && asked()[notes] == 2 }
        settle()
        assertEquals(mapOf(wikipedia to 2, notes to 2, forecast to 2), asked())
    }

    @Test fun `a link stays in the settings file and out of everything else`() {
        ShadowLog.clear()
        val c = controller()
        c.add("https://$notes/a.xml?key=$secret")
        c.edit { update { it.copy(headlinesOn = true) } }
        reply = { request -> throw IOException("failed: ${request.url}") }
        scope.launch { c.keepFresh() }
        time.advanceTimeBy(minutes(30))
        until("failed") { c.state.value.feedProblems.size == 2 }
        assertFalse(secret in c.refusal("https://$notes/b.xml?key=$secret"))
        assertFalse(secret in c.state.value.toString())
        assertFalse(secret in c.state.value.wanted().toString())
        assertTrue(file.isFile)
        assertFalse(secret in file.readText())
        assertTrue(ShadowLog.getLogs().none { secret in it.msg.orEmpty() || secret in it.throwable?.stackTraceToString().orEmpty() })
        val holders = app.dataDir.walkTopDown().filter { it.isFile && secret in it.readText() }.map { it.relativeTo(app.noBackupFilesDir).path }.toList()
        assertEquals(listOf("saver/appearance.json"), holders)
    }

    @Test fun `headlines come back after a restart, and go with their feed or an erase`() {
        val c = controller()
        c.add("https://$notes/a.xml")
        c.edit { update { it.copy(headlinesOn = true, wikipediaOn = false) } }
        val again = controller()
        assertEquals(listOf("One", "Two"), again.state.value.shownReadings().single().titles())
        again.edit { removeFeed(again.state.value.prefs.feeds.single().key) }
        assertEquals("[]", file.readText())
        assertEquals(emptyMap(), again.state.value.headlines)

        file.writeText("synthetic headlines")
        again.beginErase()
        assertEquals(emptyList(), runBlocking { StoreLock.mutex.withLock { again.eraseLocked() } })
        assertFalse(file.exists())
    }

    @Test fun `a read that lands after its feed was removed is dropped`() {
        val c = controller()
        c.add("https://$notes/a.xml")
        c.edit { update { it.copy(headlinesOn = true, wikipediaOn = false) } }
        val gate = java.util.concurrent.CountDownLatch(1)
        reply = { gate.await(); ok(rss("Late")) }
        scope.launch { c.keepFresh() }
        time.advanceTimeBy(minutes(30))
        until("asked") { requests.size == 2 }
        c.edit { removeFeed(c.state.value.prefs.feeds.single().key) }
        gate.countDown()
        settle()
        assertEquals(emptyMap(), c.state.value.headlines)
    }

    @Test fun `five feeds at most`() {
        val c = controller()
        repeat(6) { c.add("https://$notes/$it.xml") }
        assertEquals(5, c.state.value.prefs.feeds.size)
    }

    @Test fun `adding a feed, its row, and removing it`() {
        val c = SaverController(app, uiScope, SaverWeatherSource(http), source()) { error(it) }
        VmHarness.idleUntil("saver loaded") { c.state.value.ready && !c.state.value.busy }
        c.update { it.copy(headlinesOn = true) }
        VmHarness.idleUntil("on") { !c.state.value.busy }
        var closed = 0
        compose.setContent {
            CremaTheme { Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                val library by c.state.collectAsState()
                // The sheet's content without its dialog, as in SaverWeatherTest.
                AddFeedForm(c, enabled = true) { closed++ }
                SaverHeadlineRows(c, library, enabled = true)
            } }
        }
        fun shown(text: String) = VmHarness.idleUntil(text) {
            compose.waitForIdle(); compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNode(hasSetTextAction()).performTextReplacement("example.org/coffee")
        reply = { ok("<html></html>") }
        compose.onNodeWithText("Check").performClick()
        shown("That page isn’t an RSS, Atom or JSON feed. Look for a “feed” or “RSS” link on the site.")
        reply = { ok(rss("One", "Two")) }
        compose.onNode(hasSetTextAction()).performTextReplacement("$notes/a.xml?key=$secret")
        compose.onNodeWithText("Check").performClick()
        shown("Coffee notes · 2 items")
        compose.onNodeWithText("“One”").assertIsDisplayed()
        compose.onNodeWithText("Add").performClick()
        VmHarness.idleUntil("added") { c.state.value.prefs.feeds.size == 1 && !c.state.value.busy }
        assertEquals(1, closed)
        val at = saverClockText(c.state.value.headlines.values.single().atUnixMs)
        shown("$notes · 2 items · read $at")
        compose.onNodeWithText("Coffee notes").performScrollTo().assertIsDisplayed()
        compose.onNodeWithContentDescription("Remove Coffee notes").performScrollTo().performClick()
        VmHarness.idleUntil("removed") { c.state.value.prefs.feeds.isEmpty() && !c.state.value.busy }
    }

    @Test fun `a recent headline opens its page in a browser, only on a tap`() {
        val c = SaverController(app, uiScope, SaverWeatherSource(http), source()) { error(it) }
        VmHarness.idleUntil("saver loaded") { c.state.value.ready && !c.state.value.busy }
        val page = "https://pages.example.org/one?key=$secret"
        val date = java.time.Instant.ofEpochMilli(System.currentTimeMillis() - minutes(125)).toString()
        reply = {
            ok("<rss><channel><title>Coffee notes</title><item><title>One</title><link>${page.replace("?", "?a=1&amp;")}</link><dc:date>$date</dc:date></item>" +
                "<item><title>Two</title><link>intent://x#Intent;end</link></item></channel></rss>")
        }
        ShadowLog.clear()
        var found: SaverFeedCheck? = null
        uiScope.launch { found = c.checkFeed("https://$notes/a.xml") }
        VmHarness.idleUntil("checked") { found != null }
        c.addFeed(assertIs<SaverFeedCheck.Found>(found))
        VmHarness.idleUntil("saved") { !c.state.value.busy }
        c.update { it.copy(headlinesOn = true, wikipediaOn = false) }
        VmHarness.idleUntil("added") { c.state.value.shownReadings().size == 1 && !c.state.value.busy }
        var library by androidx.compose.runtime.mutableStateOf(c.state.value)
        compose.setContent { CremaTheme { RecentHeadlines(library) } }
        val opened = org.robolectric.Shadows.shadowOf(compose.activity)
        compose.onNodeWithText("Two").performClick()
        assertEquals(null, opened.nextStartedActivity, "no link, nothing opens")
        compose.onNodeWithText("Coffee notes · your feed · 2 h ago · pages.example.org").assertIsDisplayed()
        compose.onNodeWithText("One").performClick()
        val intent = opened.nextStartedActivity
        assertEquals(page.replace("?", "?a=1&"), intent.dataString)
        // A browser, not whichever app claims the site.
        assertEquals("https:", intent.selector?.dataString)
        assertEquals(1, requests.size, "Crema never reads the page")
        assertFalse(secret in c.state.value.toString() || secret in found.toString())
        assertTrue(ShadowLog.getLogs().none { secret in it.msg.orEmpty() })

        library = c.state.value.copy(headlines = emptyMap())
        compose.onNodeWithText("Nothing read yet. Headlines are read while the screensaver is showing.").assertIsDisplayed()
    }

    // ── On the card ──────────────────────────────────────────────────────

    /** The card with clock, machine, weather and up to three long headlines; the headlines drawn. */
    private fun card(background: SaverBackground): List<SemanticsNodeInteraction> {
        val now = System.currentTimeMillis()
        val place = SaverPlace("Lisbon", "Lisbon, Portugal", 38.72, -9.14)
        val titles = (1..3).map { "$it " + "A long headline that needs its second line on any screen ".repeat(2).trim() }
        File(app.noBackupFilesDir, "saver").mkdirs()
        val json = Json { encodeDefaults = true }
        File(app.noBackupFilesDir, "saver/appearance.json").writeText(json.encodeToString(SaverPrefs(
            background = background, nightOn = false, weatherOn = true, weatherPlace = place, headlinesOn = true, headlinesAtOnce = 3,
        )))
        File(app.noBackupFilesDir, "saver/weather.json").writeText(json.encodeToString(SaverWeather(38.72, -9.14, now, 14f, 17f, 9f, 61u, false)))
        file.writeText(json.encodeToString(listOf(SaverFeedReading(saverWikipediaKey(), "Wikipedia · In the news", titles.map { SaverFeedItem(it) }, now))))
        val c = SaverController(app, uiScope, SaverWeatherSource(http), source()) { error(it) }
        VmHarness.idleUntil("saver loaded") { c.state.value.ready && !c.state.value.busy }
        compose.setContent {
            CremaTheme {
                SaverOverlay(c, MainUiState(), flowOf(null), MutableStateFlow(android.os.SystemClock.elapsedRealtime()),
                    compose.activity.window, onWake = {}, onLeave = {})
            }
        }
        compose.waitForIdle()
        assertEquals(0, requests.size, "all fresh")
        return titles.filter { compose.onAllNodesWithText(it).fetchSemanticsNodes().isNotEmpty() }.map { compose.onNodeWithText(it) }
    }

    /** Every row in order down the card, none over the next, all on the screen. */
    private fun assertFits(headlines: List<SemanticsNodeInteraction>) {
        val rows = listOf(compose.onNodeWithText("Disconnected"), compose.onNodeWithText("14° light rain · 17° / 9°")) +
            headlines + compose.onNodeWithText("weather: Open-Meteo.com")
        val bounds = rows.map { it.getUnclippedBoundsInRoot() }
        val screen = compose.onRoot().getUnclippedBoundsInRoot()
        assertTrue(bounds.first().top > screen.top + 48.dp, "room for the clock: ${bounds.first()}")
        bounds.zipWithNext { a, b -> assertTrue(a.bottom <= b.top, "$a over $b") }
        assertTrue(bounds.last().bottom <= screen.bottom)
        assertTrue(bounds.all { it.left >= screen.left && it.right <= screen.right })
    }

    @Test fun `three headlines fit on a phone`() = card(SaverBackground.Black).let { assertEquals(3, it.size); assertFits(it) }

    @Test fun `three fit under the big centred clock`() = card(SaverBackground.Clock).let { assertEquals(3, it.size); assertFits(it) }

    @Test @Config(qualifiers = "w1280dp-h800dp-land")
    fun `three fit on a tablet`() = card(SaverBackground.Black).let { assertEquals(3, it.size); assertFits(it) }

    @Test @Config(qualifiers = "w844dp-h390dp-land")
    fun `a phone on its side shows as many as fit`() = card(SaverBackground.Black).let { assertEquals(2, it.size); assertFits(it) }

    @Test @Config(fontScale = 1.5f)
    fun `large text on a phone still fits`() = card(SaverBackground.Black).let { assertEquals(3, it.size); assertFits(it) }
}
