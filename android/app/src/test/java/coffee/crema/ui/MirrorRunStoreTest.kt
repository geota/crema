package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewModelScope
import coffee.crema.ble.proxy.Golden
import coffee.crema.core.NotificationSource
import coffee.crema.history.Stage2Rule
import coffee.crema.settings.ConfigSnapshot
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * A remote's copy of the hub's recipe run (#860, recipes-unified §7.1): its
 * copy of a hub shot names the hub's run and step as they were when the shot
 * started, and the run's record is kept once the run has closed and one of
 * its shots is here. Through the real view model and the core's own rules
 * (`mirror_shot_ref`, `mirror_run_record`).
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class MirrorRunStoreTest {
    @get:Rule val stage2 = Stage2Rule(enabled = true)
    private val store = ViewModelStore()
    private val fixture = RemoteFixture(store)

    @Before fun open() = coffee.crema.persist.SafeFile.openAllForTest()

    @After fun close() {
        VmHarness.end(store)
        fixture.kill()
    }

    private val fields = coreJson.parseToJsonElement(Golden.require("config-snapshot/recipe-fields.json")).jsonObject

    /** The hub's run from the golden in [phase], on step [current], with [done] steps done. */
    private fun hubRun(phase: String, current: String?, done: Set<String> = emptySet()): JsonObject {
        val run = fields.getValue("recipeRun").jsonObject
        val steps = run.getValue("steps").jsonArray.map {
            val id = it.jsonObject.getValue("id").jsonPrimitive.content
            val status = when (id) {
                in done -> "done"
                current -> "current"
                else -> "pending"
            }
            JsonObject(it.jsonObject + ("status" to JsonPrimitive(status)))
        }
        return JsonObject(run + mapOf("phase" to JsonPrimitive(phase), "current" to JsonPrimitive(current), "steps" to JsonArray(steps)))
    }

    private fun snapshot(run: JsonElement? = null, last: JsonElement? = null): ConfigSnapshot =
        RemoteFixture.S.copy(recipeMenu = fields["recipeMenu"], recipeRun = run, lastRun = last)

    /** The hub's run, closed: every step done. */
    private val closed = JsonObject(
        mapOf(
            "id" to JsonPrimitive("run:two"),
            "view" to hubRun("done", null, done = setOf("s_wait0001", "s_shot0001", "s_steam001")),
            "endedAtMs" to JsonPrimitive(1_796_000_100_000),
        ),
    )

    private fun feed(vm: MainViewModel, source: NotificationSource, bytes: ByteArray, at: Long) {
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(source, bytes, at.toULong()))
        // The lane reads the hub's snapshot as the shot starts: before the test pushes the next one.
        VmHarness.drainCoreLane(vm)
        VmHarness.idle()
    }

    /** The core's own test `ShotSample`; byte 17 is the frame number. */
    private fun sampleIn(frame: Int): ByteArray = intArrayOf(
        0x12, 0x34, 0x90, 0x00, 0x28, 0x00, 0x5C, 0x80, 0x00, 0x58, 0x00, 0x5A, 0x00, 0x5D, 0x00,
        0x60, 0x40, frame, 0x96,
    ).map { it.toByte() }.toByteArray()

    /** The hub's DE1 pulls a 12 s shot, as this remote sees it; [meanwhile] runs once it has started. */
    private fun pour(vm: MainViewModel, meanwhile: () -> Unit = {}) {
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(4, 5), 1_000)
        meanwhile()
        for (i in 1..48) feed(vm, NotificationSource.DE1_SHOT_SAMPLE, sampleIn(listOf(0, 2, 2, 3)[minOf(i - 1, 3)]), 1_000L + 250 * i)
        feed(vm, NotificationSource.DE1_STATE, byteArrayOf(2, 0), 1_000L + 250 * 49)
        VmHarness.idleUntil("the copy to be recorded", 5_000) { VmHarness.rows(vm).isNotEmpty() }
    }

    private fun runOf(vm: MainViewModel, id: String): JsonObject? =
        VmHarness.truthRun(vm, id)?.let { coreJson.parseToJsonElement(it).jsonObject }

    @Test
    fun `a copy names the hub's run and step as they were when the shot started`() {
        val vm = fixture.start()
        fixture.push(snapshot(hubRun("running", "s_shot0001", done = setOf("s_wait0001"))))
        // The hub moves on while the shot runs: the copy keeps what it started under.
        pour(vm) { fixture.push(snapshot(hubRun("running", "s_steam001", done = setOf("s_wait0001", "s_shot0001")))) }
        val shot = VmHarness.whole(vm, VmHarness.rows(vm).single().id)
        assertTrue(shot.mirrorCopy)
        val run = assertNotNull(VmHarness.rows(vm).single().run).jsonObject
        assertEquals("mirror:run:two", run.getValue("runId").jsonPrimitive.content)
        assertEquals("s_shot0001", run.getValue("stepId").jsonPrimitive.content)
    }

    @Test
    fun `the closed run is kept once one of its shots is here, and only once`() {
        val vm = fixture.start()
        fixture.push(snapshot(hubRun("running", "s_shot0001", done = setOf("s_wait0001"))))
        pour(vm)
        val shotId = VmHarness.rows(vm).single().id
        fixture.push(snapshot(last = closed))
        VmHarness.idleUntil("the run's record") { runOf(vm, "mirror:run:two") != null }
        val record = assertNotNull(runOf(vm, "mirror:run:two"))
        assertEquals(true, record["mirror"]?.jsonPrimitive?.content?.toBoolean())
        assertTrue(shotId in record.toString(), "it links the shot here: $record")

        // The hub sends it again after every reconnect: nothing new is written.
        val before = VmHarness.truthRun(vm, "mirror:run:two")
        var again = false
        vm.viewModelScope.launch { VmHarness.library(vm).keepMirrorRun(closed); again = true }
        VmHarness.idleUntil("the run kept again") { again }
        assertEquals(before, VmHarness.truthRun(vm, "mirror:run:two"))
    }

    @Test
    fun `a run the hub closes before its last shot ends here is kept once the shot is`() {
        val vm = fixture.start()
        fixture.push(snapshot(hubRun("running", "s_shot0001", done = setOf("s_wait0001"))))
        pour(vm) { fixture.push(snapshot(last = closed)) }
        val shotId = VmHarness.rows(vm).single().id
        VmHarness.idleUntil("the run's record") { runOf(vm, "mirror:run:two") != null }
        assertTrue(shotId in runOf(vm, "mirror:run:two").toString(), "it links the shot")
    }

    @Test
    fun `a run none of whose shots is here leaves no record`() {
        val vm = fixture.start()
        fixture.push(snapshot(last = closed))
        VmHarness.idle()
        repeat(5) { VmHarness.advance(100) }
        assertNull(runOf(vm, "mirror:run:two"))
    }
}
