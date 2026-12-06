package coffee.crema.net

import coffee.crema.core.WebhookEvents
import coffee.crema.ui.WebhookSettingsUi
import io.ktor.client.HttpClient
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.client.request.HttpRequestData
import io.ktor.http.ContentType
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpMethod
import io.ktor.http.headersOf
import io.ktor.http.HttpStatusCode
import io.ktor.http.content.TextContent
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import org.junit.Test
import java.io.IOException
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** #661: the sender POSTs only what the core's rules allow, from the device holding the DE1. */
class WebhookSenderTest {
    private val json = Json { ignoreUnknownKeys = true }
    private val requests = mutableListOf<HttpRequestData>()
    private val log = mutableListOf<String>()
    private var status = HttpStatusCode.OK
    private var fail: Exception? = null
    private var location: String? = null

    /** On the test's dispatcher, so the scheduler runs the whole send. */
    private fun TestScope.http() = HttpClient(
        MockEngine.create {
            dispatcher = StandardTestDispatcher(testScheduler)
            addHandler { req ->
                requests += req
                fail?.let { throw it }
                respond("", status, location?.let { headersOf(HttpHeaders.Location, it) } ?: headersOf())
            }
        },
    ) { expectSuccess = false }

    private var settings = WebhookSettingsUi(enabled = true, url = "https://Hooks.Example.com/in", events = defaultEvents())
    private var sends = true

    private fun defaultEvents() = WebhookEvents(
        shotCompleted = true, machineError = true, profileUploaded = false, scaleConnected = false, de1Connected = false,
    )

    private fun TestScope.sender() = WebhookSender(
        scope = this,
        settings = { settings },
        sends = { sends },
        log = { log += it },
        json = json,
        http = http(),
        io = StandardTestDispatcher(testScheduler),
        now = { 1_700_000_000_000L },
    )

    private val payload = buildJsonObject { put("profileName", "Classic") }

    @Test
    fun `an event on posts the body to the normalized URL`() = runTest {
        sender().fire("shotCompleted", payload)
        advanceUntilIdle()
        val req = requests.single()
        assertEquals(HttpMethod.Post, req.method)
        assertEquals("https://hooks.example.com/in", req.url.toString())
        val body = req.body as TextContent
        assertEquals(ContentType.Application.Json, body.contentType)
        val sent = json.parseToJsonElement(body.text).jsonObject
        assertEquals("shotCompleted", sent["type"]!!.jsonPrimitive.content)
        assertEquals(payload, sent["payload"])
        assertEquals(1_700_000_000_000L, sent["timestamp"]!!.jsonPrimitive.long)
    }

    @Test
    fun `nothing goes out when off, the event is off, the URL is refused, or this device doesn't send`() = runTest {
        val s = sender()
        s.fire("scaleConnected", payload) // off by default
        settings = settings.copy(enabled = false)
        s.fire("shotCompleted", payload)
        settings = settings.copy(enabled = true, url = "http://evil.example/x")
        s.fire("shotCompleted", payload)
        settings = settings.copy(url = "https://еxample.com/h")
        s.fire("shotCompleted", payload)
        settings = settings.copy(url = "https://ok.example/h")
        sends = false // a remote, or a replay
        s.fire("shotCompleted", payload)
        advanceUntilIdle()
        assertEquals(emptyList(), requests)
    }

    @Test
    fun `a failed send is a log line, never thrown`() = runTest {
        status = HttpStatusCode.InternalServerError
        sender().fire("machineError", payload)
        advanceUntilIdle()
        fail = IOException("no route")
        sender().fire("machineError", payload)
        advanceUntilIdle()
        assertEquals(
            listOf(
                "Webhook machineError to https://hooks.example.com: the server answered 500",
                "Webhook machineError to https://hooks.example.com failed: IOException: no route",
            ),
            log,
        )
        assertEquals(2, requests.size)
    }

    @Test
    fun `send test reports the status or why it failed`() = runTest {
        val s = sender()
        assertEquals("Sent, the server answered 200", s.sendTest("https://hooks.example.com/in"))
        val test = json.parseToJsonElement((requests.single().body as TextContent).text).jsonObject
        assertEquals("test", test["type"]!!.jsonPrimitive.content)
        assertEquals("Hello from Crema", test["payload"]!!.jsonObject["message"]!!.jsonPrimitive.content)
        status = HttpStatusCode.NotFound
        assertEquals("Failed: the server answered 404", s.sendTest("https://hooks.example.com/in"))
        fail = IOException("timeout")
        assertEquals("Failed: timeout", s.sendTest("https://hooks.example.com/in"))
        // A refused URL never reaches the network; the core's reason is the line.
        val before = requests.size
        assertEquals("Failed: Use an https:// address (http:// only to localhost).", s.sendTest("http://evil.example/x"))
        assertEquals("Failed: no URL set", s.sendTest("  "))
        assertEquals(before, requests.size)
    }

    @Test
    fun `the payloads carry the field names both shells send`() {
        val shot = shotCompletedPayload("Classic", "p1", 31_000L, 36.2f, 9.1f, 93.5f, 2.0f)
        assertEquals(
            setOf("profileName", "profileId", "duration", "finalWeight", "peakPressure", "peakTemp", "brewRatio"),
            shot.keys,
        )
        assertEquals(setOf("errorText", "machineState", "subState"), machineErrorPayload("x", "Idle", "Error").keys)
        assertEquals(setOf("profileName", "profileId", "doseG", "yieldG"), profileUploadedPayload("t", null, null, null).keys)
        assertEquals(setOf("deviceName", "deviceId"), scaleConnectedPayload(null).keys)
        assertEquals(setOf("firmwareVersion", "model", "deviceId", "deviceName"), de1ConnectedPayload(null, null, null, null).keys)
        assertTrue(shot["profileId"]!!.jsonPrimitive.content == "p1")
    }

    // A webhook URL often carries a secret (a Home Assistant webhook id, a
    // token), and logs leave the device: no line prints it past its origin.
    @Test
    fun `a token in the URL never reaches the log or the result line`() = runTest {
        val secret = "SECRET-TOKEN-123"
        val url = "https://hooks.example.com/api/webhook/$secret?key=abc456"
        settings = settings.copy(url = url)
        val s = sender()
        status = HttpStatusCode.BadGateway
        s.fire("shotCompleted", payload)
        advanceUntilIdle()
        status = HttpStatusCode.OK
        val messages = listOf(
            "Request timeout has expired [url=$url, request_timeout=5000 ms]",
            "unexpected end of stream on /api/webhook/$secret?key=abc456",
            "failed to connect to hooks.example.com/203.0.113.9 (port 443) for /api/webhook/$secret",
            "bad query key=abc456",
        )
        val results = mutableListOf<String>()
        for (m in messages) {
            fail = IOException(m)
            s.fire("shotCompleted", payload)
            advanceUntilIdle()
            results += s.sendTest(url)
        }
        assertEquals(1 + messages.size, log.size)
        for (line in log + results) {
            assertTrue(secret !in line && "abc456" !in line && "/api/webhook" !in line, line)
        }
        assertTrue(log.all { "https://hooks.example.com" in it }, log.toString())
        assertEquals("Failed: Request timeout has expired [url=https://hooks.example.com…, request_timeout=5000 ms]", results[0])
    }

    @Test
    fun `the origin drops the path, query and any user info`() {
        assertEquals("https://h.example:8443", urlOrigin("https://u:p@h.example:8443/a/b?c=d#e"))
        assertEquals("http://localhost", urlOrigin("http://localhost?token=x"))
    }

    // review-759: the URL pattern stops at a comma, so the URL's own tail goes first.
    @Test
    fun `a comma in the secret doesn't leave its end behind`() = runTest {
        val url = "https://hooks.example.com/api/webhook/abc?token=s3cr,et99"
        assertEquals(
            "Request timeout has expired [url=https://hooks.example.com…, request_timeout=5000 ms]",
            scrubUrls("Request timeout has expired [url=$url, request_timeout=5000 ms]", url),
        )
        settings = settings.copy(url = url)
        fail = IOException("Request timeout has expired [url=$url, request_timeout=5000 ms]")
        val s = sender()
        s.fire("shotCompleted", payload)
        advanceUntilIdle()
        val result = s.sendTest(url)
        for (line in log + result) {
            assertTrue("s3cr" !in line && "et99" !in line && "webhook/abc" !in line, line)
        }
    }

    // A POST answered with a redirect is not followed to another host or to http.
    @Test
    fun `a redirect is logged, never followed`() = runTest {
        status = HttpStatusCode.TemporaryRedirect
        location = "http://other.example/x"
        sender().fire("shotCompleted", payload)
        advanceUntilIdle()
        assertEquals(1, requests.size)
        assertEquals(listOf("Webhook shotCompleted to https://hooks.example.com: the server answered 307"), log)
    }
}
