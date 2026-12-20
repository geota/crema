package coffee.crema.visualizer

import android.content.ContextWrapper
import coffee.crema.history.row
import coffee.crema.history.rows
import coffee.crema.history.StoredShot
import coffee.crema.security.SecretBox
import coffee.crema.security.SecretCipher
import coffee.crema.ui.TelemetrySample
import coffee.crema.waitUntil
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.client.engine.mock.toByteArray
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.http.headersOf
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException
import java.nio.file.Files

/**
 * F17: Android retries Visualizer uploads in the background, and keeps the
 * session on a transient token-refresh failure. Both decisions are the core's
 * (`visualizer_queue_decision`, `classify_token_refresh_failure`, host-built).
 */
class VisualizerRetryQueueTest {
    @org.junit.Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    private val json = Json { ignoreUnknownKeys = true }
    private val dir: File = Files.createTempDirectory("viz-retry").toFile()
    private val context = object : ContextWrapper(null) {
        override fun getFilesDir(): File = dir
    }
    private val box = SecretBox(
        object : SecretCipher {
            override fun seal(plain: ByteArray) = ByteArray(12) + plain
            override fun open(sealed: ByteArray) = sealed.copyOfRange(12, sealed.size)
        },
    )
    private val store = VisualizerStore(context, json, box)

    /** What the server answers each `POST /shots/upload` with, in turn (then the last). */
    private val uploadReplies = ArrayDeque<Pair<HttpStatusCode, String>>()
    private var lastReply = HttpStatusCode.OK to """{"id":"v-1"}"""
    private val uploads = mutableListOf<String>()
    /** Each upload's JSON body, in turn. */
    private val uploadBodies = mutableListOf<String>()
    private val deletes = mutableListOf<String>()
    private var deleteStatus = HttpStatusCode.NoContent
    /** Set: each upload waits on it (an upload in flight holds its shot). */
    @Volatile private var uploadGate: CompletableDeferred<Unit>? = null
    private val engine = MockEngine { req ->
        val path = req.url.encodedPath
        if (path.endsWith("/shots/upload")) {
            uploadGate?.let { gate ->
                uploads += path
                gate.await()
                return@MockEngine respond(lastReply.second, lastReply.first, headersOf(HttpHeaders.ContentType, "application/json"))
            }
            uploadBodies += String(req.body.toByteArray(), Charsets.UTF_8)
            val reply = uploadReplies.removeFirstOrNull() ?: lastReply
            lastReply = reply
            uploads += path
            respond(reply.second, reply.first, headersOf(HttpHeaders.ContentType, "application/json"))
        } else if (req.method.value == "DELETE") {
            deletes += path
            respond("{}", deleteStatus, headersOf(HttpHeaders.ContentType, "application/json"))
        } else {
            respond("{}", HttpStatusCode.OK, headersOf(HttpHeaders.ContentType, "application/json"))
        }
    }
    private val client = VisualizerClient(json, engine, retryBaseDelayMs = 1)
    private val job = SupervisorJob()
    /** The sync's dispatcher, so a test can tell when its work has all run. */
    private val lane = coffee.crema.TrackedDispatcher()
    private val notices = mutableListOf<String>()
    private val synced = mutableMapOf<String, String>()
    private val history = mutableMapOf<String, StoredShot>()
    private var clock = 1_800_000_000_000L
    /** The store's read fails, as an I/O error would (#310 P4a). */
    @Volatile private var readFails = false
    private var refresh: suspend (String) -> TokenSet = { error("no refresh expected") }

    private val sample = TelemetrySample(
        elapsedMs = 0, pressure = 9f, flow = 2f, headTemp = 93f, mixTemp = 92f, weight = null, weightFlow = null,
        dispensedVolume = 0f, resistance = null, resistanceWeight = null, setHeadTemp = 93f, setGroupPressure = 9f,
        setGroupFlow = 0f, frameNumber = 1,
    )

    private fun shot(id: String, samples: List<TelemetrySample> = listOf(sample)) =
        StoredShot(id = id, completedAtMs = 1, durationMs = 30_000, profileName = "Test", samples = samples)
            .also { history[id] = it }

    private fun sync(
        expiredTokens: Boolean = false,
        watcher: NetworkWatcher? = null,
        keepStore: Boolean = false,
        awaitRows: suspend () -> Unit = {},
        waits: MutableList<Long>? = null,
        shotsLoaded: () -> Boolean = { true },
        historyRefused: () -> Boolean = { false },
    ) = VisualizerSync(
        store = store,
        client = client,
        json = json,
        scope = CoroutineScope(job + lane),
        clientId = "cid",
        appVersion = "t",
        notify = { notices += it },
        onShotSynced = { local, remote ->
            synced[local] = remote
            history[local] = history.getValue(local).copy(visualizerId = remote)
        },
        currentShot = { history[it]?.row() },
        loadShot = { if (readFails) throw coffee.crema.history.HistoryReadException("test") else history[it] },
        now = { clock },
        refreshTokens = { refresh(it) },
        networkWatcher = watcher,
        // [waits] turns the timers on, each wait recorded and never ending.
        retryTimers = waits != null,
        awaitRows = awaitRows,
        shotsLoaded = shotsLoaded,
        historyRefused = historyRefused,
        retryDelay = { ms -> waits?.add(ms); awaitCancellation() },
    ).also { s ->
        runBlocking {
            if (!keepStore) {
                val expiresAt = if (expiredTokens) 0L else System.currentTimeMillis() + 3_600_000
                store.save(VisualizerState(tokens = TokenSet("tok", "rt", expiresAt = expiresAt)))
            }
            s.load()
        }
    }

    private fun settle() = runBlocking { repeat(3) { job.children.toList().forEach { it.join() } } }

    private fun queue() = runBlocking { store.load().retryQueue }

    /** The fake network watcher's registered callback. */
    private val onAvailableHolder = arrayOfNulls<() -> Unit>(1)

    @After
    fun tearDown() {
        job.cancel()
        client.close()
        dir.deleteRecursively()
    }

    // ── #310 P4a: every upload reads its shot whole, just before it goes ────

    @Test
    fun `an upload reads the shot whole, so a row that holds no curve still sends the stored one`() {
        val s = sync()
        val stored = shot("s1")
        // The row a screen or a backlog hands in: no samples in memory.
        assertTrue(s.uploadShot(stored.copy(samples = emptyList()).row(), silent = true))
        settle()
        assertEquals(1, uploads.size)
        assertEquals(mapOf("s1" to "v-1"), synced)
        assertFalse("no 'no telemetry' refusal: $notices", notices.any { "telemetry" in it })
    }

    @Test
    fun `an upload whose shot can't be read just now is queued for a retry, never dropped`() {
        val s = sync()
        shot("s1")
        readFails = true
        assertTrue(s.uploadShot(history.getValue("s1").row(), silent = true))
        settle()
        assertTrue("nothing went: $uploads", uploads.isEmpty())
        assertTrue("queued: ${queue()}", queue().any { it.shotId == "s1" })
        assertTrue("still owed", s.inBacklog(history.getValue("s1").row()))
        readFails = false
        clock += 24L * 60 * 60 * 1000
        runBlocking { s.drainRetryQueue() }
        assertEquals(mapOf("s1" to "v-1"), synced)
    }

    // ── F17.3: the session survives a transient refresh failure ─────────────

    @Test
    fun `offline, a 503 or a proxy page keeps the session and queues the upload`() {
        val failures: List<Throwable> = listOf(
            IOException("offline"),
            TokenEndpointError(503, "", "HTTP 503"),
            TokenEndpointError(403, "<html>proxy</html>", "HTTP 403"),
        )
        for ((i, failure) in failures.withIndex()) {
            notices.clear()
            refresh = { throw failure }
            val s = sync(expiredTokens = true)
            s.uploadShot(shot("s$i").row(), silent = true)
            settle()
            assertNotNull("session kept after $failure", runBlocking { store.load().tokens })
            assertFalse("no expired notice: $notices", notices.any { "expired" in it })
            assertTrue("queued after $failure: ${queue()}", queue().any { it.shotId == "s$i" })
        }
    }

    @Test
    fun `invalid_grant signs out and queues nothing`() {
        refresh = { throw TokenEndpointError(400, """{"error":"invalid_grant"}""", "invalid_grant") }
        val s = sync(expiredTokens = true)
        s.uploadShot(shot("s1").row(), silent = true)
        settle()
        assertNull(runBlocking { store.load().tokens })
        assertTrue(notices.any { "ended this sign-in" in it })
        assertTrue(queue().isEmpty())
    }

    // ── F17.4: background retries ────────────────────────────────────────────

    @Test
    fun `a failed upload is retried at the core backoff and binds the id`() {
        uploadReplies += HttpStatusCode.ServiceUnavailable to "{}"
        uploadReplies += HttpStatusCode.ServiceUnavailable to "{}"
        uploadReplies += HttpStatusCode.ServiceUnavailable to "{}"
        uploadReplies += HttpStatusCode.ServiceUnavailable to "{}"
        val s = sync()
        s.uploadShot(shot("s1").row(), silent = true)
        settle()
        val entry = queue().single()
        assertEquals(1, entry.attempts)
        assertTrue("2 s, plus up to 25%: ${entry.nextAttemptAt - clock}", entry.nextAttemptAt - clock in 2_000..2_500)
        // Not due yet: nothing is retried.
        assertEquals(0, runBlocking { s.drainRetryQueue() })
        lastReply = HttpStatusCode.OK to """{"id":"v-9"}"""
        uploadReplies.clear()
        clock = entry.nextAttemptAt
        assertEquals(1, runBlocking { s.drainRetryQueue() })
        assertEquals("v-9", synced["s1"])
        assertTrue(queue().isEmpty())
    }

    @Test
    fun `a history that came up refused keeps the queue and the pending edits`() {
        lastReply = HttpStatusCode.ServiceUnavailable to "{}"
        val s = sync()
        s.uploadShot(shot("s1").row(), silent = true)
        settle()
        val entry = queue().single()
        // The next launch: the store came up lost or unavailable, so no row reads back.
        history.clear()
        runBlocking {
            val held = store.load()
            store.save(held.copy(pendingEdits = mapOf("e1" to PendingEdit(annotations = true)), prefs = held.prefs.copy(shotsDirection = "two-way")))
        }
        val blocked = sync(keepStore = true, historyRefused = { true })
        clock = entry.nextAttemptAt
        assertEquals(0, runBlocking { blocked.drainRetryQueue() })
        assertEquals(listOf("s1"), queue().map { it.shotId })
        assertEquals(setOf("e1"), runBlocking { store.load() }.pendingEdits.keys)
    }

    @Test
    fun `an upload is dropped after its third attempt`() {
        lastReply = HttpStatusCode.ServiceUnavailable to "{}"
        val s = sync()
        s.uploadShot(shot("s1").row(), silent = true)
        settle()
        clock += 10_000
        runBlocking { s.drainRetryQueue() }
        assertEquals(2, queue().single().attempts)
        clock += 10_000
        runBlocking { s.drainRetryQueue() }
        assertTrue("dropped after three: ${queue()}", queue().isEmpty())
        assertNull(synced["s1"])
    }

    @Test
    fun `the quota or a 429 stops the drain`() {
        lastReply = HttpStatusCode.ServiceUnavailable to "{}"
        val s = sync()
        s.uploadShot(shot("a").row(), silent = true)
        settle()
        s.uploadShot(shot("b").row(), silent = true)
        settle()
        assertEquals(2, queue().size)
        clock += 10_000
        val before = uploads.size
        lastReply = HttpStatusCode.UnprocessableEntity to """{"error":"You've reached your daily limit of 30 shots."}"""
        runBlocking { s.drainRetryQueue() }
        assertEquals("one try, then stop", before + 1, uploads.size)
        assertEquals("the quota drops the first, the second waits", listOf("b"), queue().map { it.shotId })
        assertTrue(notices.any { "free plan" in it })

        lastReply = HttpStatusCode.TooManyRequests to "{}"
        s.uploadShot(shot("c").row(), silent = true)
        settle()
        clock += 10 * 60_000
        val before429 = uploads.size
        runBlocking { s.drainRetryQueue() }
        assertEquals("a 429 stops after one", before429 + 1, uploads.size)
    }

    @Test
    fun `a deleted or synced shot leaves the queue, and the queue survives a reload`() {
        lastReply = HttpStatusCode.ServiceUnavailable to "{}"
        val s = sync()
        s.uploadShot(shot("gone").row(), silent = true)
        s.uploadShot(shot("done").row(), silent = true)
        settle()
        assertEquals(setOf("gone", "done"), queue().map { it.shotId }.toSet())
        // A new controller over the same store sees the queue.
        val reloaded = sync()
        history.remove("gone")
        history["done"] = history.getValue("done").copy(visualizerId = "v-elsewhere")
        clock += 10_000
        val before = uploads.size
        runBlocking { reloaded.drainRetryQueue() }
        assertEquals("nothing uploaded", before, uploads.size)
        assertTrue(queue().isEmpty())
    }

    @Test
    fun `a network coming back drains, at most once per spacing, and a success drains`() {
        lastReply = HttpStatusCode.ServiceUnavailable to "{}"
        var onAvailable: (() -> Unit)? = null
        val watcher = object : NetworkWatcher {
            override fun start(onAvailable: () -> Unit) {
                setCallback(onAvailable)
            }

            override fun stop() = setCallback(null)

            fun setCallback(cb: (() -> Unit)?) {
                onAvailableHolder[0] = cb
            }
        }
        val s = sync(watcher = watcher)
        s.uploadShot(shot("s1").row(), silent = true)
        settle()
        s.onForegroundChanged(true)
        onAvailable = onAvailableHolder[0]
        assertNotNull("registered in the foreground", onAvailable)
        lastReply = HttpStatusCode.OK to """{"id":"v-net"}"""
        clock += 10_000
        onAvailable!!.invoke()
        settle()
        assertEquals("v-net", synced["s1"])
        // A flapping network can't drain in a loop.
        lastReply = HttpStatusCode.ServiceUnavailable to "{}"
        s.uploadShot(shot("s2").row(), silent = true)
        settle()
        clock += 10_000
        val before = uploads.size
        onAvailable!!.invoke()
        settle()
        assertEquals("inside the spacing: no drain", before, uploads.size)
        s.onForegroundChanged(false)
        assertNull("unregistered in the background", onAvailableHolder[0])

        // A live upload's success drains what is waiting (the sync tail).
        lastReply = HttpStatusCode.OK to """{"id":"v-tail"}"""
        s.uploadShot(shot("s3").row(), silent = true)
        settle()
        assertEquals("v-tail", synced["s2"])
    }

    /** AC-F17.6: a remote delete that failed is retried by the next drain; a
     *  signed-out one waits for a sign-in. */
    @Test
    fun `tombstone deletes ride the drain`() {
        deleteStatus = HttpStatusCode.InternalServerError
        val s = sync()
        s.tombstoneShot("s1", "v-1", deleteRemote = true)
        settle()
        assertEquals(listOf("s1"), s.shotTombstones.map { it.id })
        deleteStatus = HttpStatusCode.NoContent
        val before = deletes.size
        runBlocking { s.drainRetryQueue() }
        assertEquals("not retried inside its backoff", before, deletes.size)
        clock += 60 * 60_000
        runBlocking { s.drainRetryQueue() }
        assertTrue("retried", deletes.size > before)
        assertTrue("purged: ${s.shotTombstones}", s.shotTombstones.isEmpty())

        // Signed out: the delete is not attempted, and the tombstone stays.
        deleteStatus = HttpStatusCode.InternalServerError
        s.tombstoneShot("s2", "v-2", deleteRemote = true)
        settle()
        runBlocking { store.save(store.load().copy(tokens = null)) }
        val out = sync(keepStore = true)
        assertEquals(listOf("s2"), out.shotTombstones.map { it.id })
        val tries = deletes.size
        runBlocking { out.drainRetryQueue() }
        assertEquals("parked while signed out", tries, deletes.size)
        assertEquals(listOf("s2"), out.shotTombstones.map { it.id })
    }

    /** #331: nothing else re-offers a delete whose local row is gone, so one
     *  time can fix never stops: past its attempts it parks an hour at a time. */
    @Test
    fun `delete_after_3_failures_retries`() {
        deleteStatus = HttpStatusCode.InternalServerError
        val s = sync()
        s.tombstoneShot("s1", "v-1", deleteRemote = true)
        settle()
        repeat(6) {
            clock += 2 * 60 * 60_000
            runBlocking { s.drainRetryQueue() }
        }
        assertTrue("still trying: $deletes", deletes.size >= 6)
        val parked = s.shotTombstones.single()
        assertTrue("the remote delete stands", parked.deleteRemote)
        assertEquals("parking spends no attempt", 2, parked.attempts)
        assertEquals("parked an hour", clock + 60 * 60_000, parked.nextAttemptAt)

        val tries = deletes.size
        clock += 30 * 60_000
        runBlocking { s.drainRetryQueue() }
        assertEquals("not before the hour is up", tries, deletes.size)

        deleteStatus = HttpStatusCode.NoContent
        clock += 30 * 60_000
        runBlocking { s.drainRetryQueue() }
        assertEquals("a later try lands", tries + 1, deletes.size)
        assertTrue("purged: ${s.shotTombstones}", s.shotTombstones.isEmpty())
    }

    /** F17 validation P3: a terminal failure (403) stops the remote delete; the
     *  tombstone stays, so the copy is still never pulled back. */
    @Test
    fun `a terminal failure stops the delete and keeps the tombstone`() {
        deleteStatus = HttpStatusCode.Forbidden
        val s = sync()
        s.tombstoneShot("s2", "v-2", deleteRemote = true)
        settle()
        clock += 60 * 60_000
        runBlocking { s.drainRetryQueue() }
        assertEquals("a 403 is not retried: $deletes", 1, deletes.size)
        assertEquals(listOf(false), s.shotTombstones.map { it.deleteRemote })
    }

    /** F17 validation P2: a due shot another upload holds is pushed back, not
     *  left due, so the scheduled drain doesn't re-run at once. */
    @Test
    fun `a queued shot another upload holds does not make the drain spin`() {
        val waits = java.util.Collections.synchronizedList(mutableListOf<Long>())
        runBlocking {
            store.save(
                VisualizerState(
                    tokens = TokenSet("tok", "rt", expiresAt = System.currentTimeMillis() + 3_600_000),
                    retryQueue = listOf(QueuedUpload("s1", 1, clock)),
                ),
            )
        }
        val s = sync(keepStore = true, waits = waits)
        val gate = CompletableDeferred<Unit>().also { uploadGate = it }
        s.uploadShot(shot("s1").row(), silent = true)
        waitUntil("the live upload's POST") { uploads.isNotEmpty() }
        assertEquals("the live upload is in flight", 1, uploads.size)

        assertEquals(0, runBlocking { s.drainRetryQueue() })
        assertEquals(clock + VisualizerSync.CLAIMED_RETRY_MS, queue().single().nextAttemptAt)
        awaitWait(waits)
        assertEquals("one wait, a few seconds long: $waits", listOf(VisualizerSync.CLAIMED_RETRY_MS), waits.toList())
        assertEquals("no second upload", 1, uploads.size)
        gate.complete(Unit)
    }

    /** F17 validation P2: a pass stopped by a 429 leaves the next entry due;
     *  the drain it schedules still waits at least the minimum. */
    @Test
    fun `a drain never schedules itself for a time already past`() {
        val waits = java.util.Collections.synchronizedList(mutableListOf<Long>())
        runBlocking {
            store.save(
                VisualizerState(
                    tokens = TokenSet("tok", "rt", expiresAt = System.currentTimeMillis() + 3_600_000),
                    retryQueue = listOf(QueuedUpload("s1", 1, clock), QueuedUpload("s2", 1, clock)),
                ),
            )
        }
        shot("s1"); shot("s2")
        lastReply = HttpStatusCode.TooManyRequests to "{}"
        val s = sync(keepStore = true, waits = waits)
        runBlocking { s.drainRetryQueue() }
        assertEquals("the 429 stopped the pass", 1, uploads.size)
        assertEquals("s2 is still due", clock, queue().single { it.shotId == "s2" }.nextAttemptAt)
        awaitWait(waits)
        assertEquals("the next drain waits the minimum: $waits", listOf(VisualizerSync.MIN_DRAIN_DELAY_MS), waits.toList())
    }

    /** The drain's timer starts on its own coroutine, after the call that
     *  scheduled it returns: wait for its first wait, then for the sync's work
     *  to have all run, so a second wait would be there too (#1015: read at
     *  once, it was sometimes still empty). */
    private fun awaitWait(waits: List<Long>) {
        waitUntil("the drain's timer") { waits.isNotEmpty() }
        lane.awaitIdle("the sync's work to run")
    }

    /** F10 validation P1-2: a queued upload waits for the stored series to
     *  load, then sends the shot as history holds it (with its samples). */
    @Test
    fun `the drain waits for the stored series and uploads them`() {
        runBlocking {
            store.save(
                VisualizerState(
                    tokens = TokenSet("tok", "rt", expiresAt = System.currentTimeMillis() + 3_600_000),
                    retryQueue = listOf(QueuedUpload("s1", 1, clock)),
                ),
            )
        }
        shot("s1", samples = emptyList()) // the row, before its series has loaded
        val loaded = CompletableDeferred<Unit>()
        val waiting = java.util.concurrent.atomic.AtomicBoolean(false)
        val s = sync(keepStore = true, awaitRows = { waiting.set(true); loaded.await() })
        val drain = CoroutineScope(Dispatchers.Default).async { s.drainRetryQueue() }
        waitUntil("the drain to wait for the series") { waiting.get() }
        assertTrue("nothing uploaded before the series load: $uploads", uploads.isEmpty())
        history["s1"] = history.getValue("s1").copy(
            samples = List(4) { n -> coffee.crema.ui.TelemetrySample(elapsedMs = n * 250L, pressure = 8f, flow = 2f, headTemp = 93f, mixTemp = 92f, weight = null, weightFlow = null, dispensedVolume = 0f, resistance = null, resistanceWeight = null, setHeadTemp = 93f, setGroupPressure = 9f, setGroupFlow = 0f, frameNumber = 1) },
        )
        loaded.complete(Unit)
        assertEquals(1, runBlocking { drain.await() })
        val body = json.parseToJsonElement(uploadBodies.single()).jsonObject
        assertEquals(4, body.getValue("elapsed").jsonArray.size)
    }

    /** F10 validation P3: a restored or re-imported shot drops its tombstone,
     *  so a pending remote delete doesn't remove the copy it points at. */
    @Test
    fun `a restored shot's tombstone is forgotten and its remote delete never runs`() {
        deleteStatus = HttpStatusCode.InternalServerError
        val s = sync()
        s.tombstoneShot("s1", "v-1", deleteRemote = true)
        settle()
        assertEquals("the delete is pending", listOf("s1"), s.shotTombstones.map { it.id })
        val tries = deletes.size
        s.forgetTombstones(listOf("s1"))
        settle()
        assertTrue(runBlocking { store.load() }.shotTombstones.isEmpty())
        clock += 60 * 60_000
        runBlocking { s.drainRetryQueue() }
        assertEquals("no delete after the restore", tries, deletes.size)
    }

    @Test
    fun `non_brew_no_samples_refused - a queued shot leaves the queue with no POST`() {
        val s = sync()
        runBlocking {
            store.save(store.load().copy(retryQueue = listOf(QueuedUpload("s1", 0, 0L))))
            s.load()
        }
        shot("s1", samples = emptyList())

        val uploaded = runBlocking { s.drainRetryQueue() }

        assertEquals(0, uploaded)
        assertEquals(emptyList<String>(), uploads)
        assertEquals(emptyList<QueuedUpload>(), runBlocking { store.load() }.retryQueue)
        assertEquals(emptyMap<String, String>(), synced)
    }

    /** #488 batch 6: a replay is never uploaded (core `upload_refused_shot`),
     *  with its telemetry and all, and is never in the backlog. */
    @Test
    fun `a replay is never uploaded or in the backlog`() {
        val s = sync()
        runBlocking { s.load() }
        val replay = shot("s1").copy(replay = true).also { history["s1"] = it }

        assertFalse(s.inBacklog(replay.row()))
        assertFalse(s.canUpload(replay.row()))
        assertTrue(s.uploadShot(replay.row()))
        waitUntil("the refusal") { notices.isNotEmpty() }

        assertEquals(listOf("Visualizer upload failed: ${REPLAY_NOT_UPLOADED}"), notices.toList())
        assertEquals(emptyList<String>(), uploads)
        assertEquals(emptyList<QueuedUpload>(), runBlocking { store.load() }.retryQueue)
    }

    @Test
    fun `non_brew_no_samples_refused - a direct upload POSTs nothing and isn't queued`() {
        val s = sync()
        runBlocking { s.load() }

        assertTrue(s.uploadShot(shot("s1", samples = emptyList()).row()))
        waitUntil("the refusal") { notices.isNotEmpty() }

        assertEquals(listOf("Visualizer upload failed: This shot has no telemetry to upload"), notices.toList())
        assertEquals(emptyList<String>(), uploads)
        assertEquals(emptyList<QueuedUpload>(), runBlocking { store.load() }.retryQueue)
    }

    @Test
    fun `a shot with no telemetry leaves the backlog once the series settle, with one log line a pass`() {
        var settled = false
        val s = sync(shotsLoaded = { settled })
        val bare = listOf(shot("a", samples = emptyList()), shot("b", samples = emptyList()))
        val good = shot("c")

        assertTrue("its curve may be on its way", s.inBacklog(bare[0].row()))
        settled = true
        assertFalse(s.inBacklog(bare[0].row()))
        assertTrue(s.noTelemetry(bare[0].row()))
        assertTrue(s.inBacklog(good.row()))
        assertFalse(s.noTelemetry(good.row()))

        val r = runBlocking { s.uploadUnsentNow((bare + good).rows()) }

        assertEquals(1, r.uploaded)
        assertEquals(1, uploads.size)
        val skips = runBlocking { store.load() }.log.filter { it.direction == "skip" }
        assertEquals(listOf("2 shots have no telemetry to upload"), skips.map { it.error })
    }
}
