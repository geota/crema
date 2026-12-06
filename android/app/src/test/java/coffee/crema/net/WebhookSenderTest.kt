package coffee.crema.net

import coffee.crema.core.WebhookEvents
import coffee.crema.ui.WebhookSettingsUi
import io.ktor.client.HttpClient
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.client.request.HttpRequestData
import io.ktor.http.ContentType
import io.ktor.http.HttpMethod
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

    /** On the test's dispatcher, so the scheduler runs the whole send. */
    private fun TestScope.http() = HttpClient(
        MockEngine.create {
            dispatcher = StandardTestDispatcher(testScheduler)
            addHandler { req ->
                requests += req
                fail?.let { throw it }
                respond("", status)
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
        assertEquals(listOf("Webhook machineError: the server answered 500", "Webhook machineError failed: no route"), log)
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
}
