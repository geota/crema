package coffee.crema.ui

import android.app.Application
import android.net.Uri
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.ShotMachine
import coffee.crema.core.ShotPatch
import coffee.crema.decent.UniffiDecentCore
import coffee.crema.decent.decentShotRecordJson
import coffee.crema.visualizer.PulledParts
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * TDS and extraction yield a file brings stay on the shot (#767): each import
 * keeps them, the uploads and exports carry them as web's do, and an edit, a
 * pull or a restore doesn't drop them.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ShotTdsKeptTest {
    private val store = ViewModelStore()

    @After
    fun tearDown() {
        VmHarness.end(store)
    }

    private val coreFixtures = File("../../core/de1-domain/tests/fixtures")

    /** A de1app `.shot`, as its DYE plugin saves one with a refractometer reading. */
    private val legacyShot = File(coreFixtures, "de1app/simulated_1.shot").readText()
        .replace("drink_tds 0", "drink_tds 8.5").replace("drink_ey 0", "drink_ey 20.5")

    private val v2Shot = """{
        "version": 2, "clock": 1710510622, "date": "Fri Mar 15 14:10:22 CET 2024",
        "elapsed": [0.0, 1.0],
        "pressure": {"pressure": [0.0, 9.0], "goal": [0.0, 9.0]},
        "flow": {"flow": [0.0, 2.5], "goal": [0.0, 0.0]},
        "temperature": {"basket": [22.0, 93.0], "mix": [22.0, 93.0], "goal": [93.0, 93.0]},
        "totals": {"weight": [0.0, 8.5]},
        "meta": {"shot": {"enjoyment": 75, "notes": "Good body", "tds": 8.5, "ey": 20.5}, "grinder": {"setting": "15"}, "in": 18.0, "out": 36.0}
    }"""

    /** Web's own history export, its shot given a reading. */
    private val cremaExport = File(coreFixtures, "shots/web-shots.crema.jsonl").readText()
        .replace("\"tds\":null", "\"tds\":8.5").replace("\"extractionYield\":null", "\"extractionYield\":20.5")

    private fun vm(): MainViewModel = VmHarness.build(store).also { VmHarness.awaitStartupLoaded(it) }

    private fun import(vm: MainViewModel, text: String): String {
        val file = File.createTempFile("tds-", ".txt").apply { writeText(text); deleteOnExit() }
        val before = vm.ui.value.userMessages.size
        vm.importShots(Uri.fromFile(file))
        VmHarness.idleUntil("the import") { vm.ui.value.userMessages.size > before }
        return vm.ui.value.userMessages.last()
    }

    private fun JsonObject.reading(tds: String, ey: String) =
        this[tds]?.jsonPrimitive?.floatOrNull to this[ey]?.jsonPrimitive?.floatOrNull

    /** What the history export says of each shot: the fields as any reader of the file sees them. */
    private fun exported(vm: MainViewModel): List<Pair<Float?, Float?>> = VmHarness.shotsJson(vm)!!.lines().drop(1)
        .filter { it.isNotBlank() }
        .map { coreJson.parseToJsonElement(it).jsonObject.getValue("metadata").jsonObject.reading("tds", "extractionYield") }

    private fun assertEverywhere(vm: MainViewModel, what: String) {
        assertEquals(listOf<Pair<Float?, Float?>>(8.5f to 20.5f), exported(vm), "$what: the history export")
        val shot = VmHarness.whole(vm, VmHarness.rows(vm).single().id)

        val upload = vm.visualizer.buildShotPayload(shot)
        assertEquals(8.5f to 20.5f, upload.getValue("meta").jsonObject.getValue("shot").jsonObject.reading("tds", "ey"), "$what: Visualizer's meta.shot")
        val settings = upload.getValue("app").jsonObject.getValue("data").jsonObject.getValue("settings").jsonObject
        assertEquals(8.5f to 20.5f, settings.reading("drink_tds", "drink_ey"), "$what: Visualizer's settings block")

        val record = coreJson.parseToJsonElement(
            decentShotRecordJson(UniffiDecentCore, coreJson, shot, ShotMachine("6262", "1352", "DE1PRO"), "test"),
        ).jsonObject
        assertEquals(8.5f to 20.5f, assertNotNull(record["annotations"]).jsonObject.reading("drinkTds", "drinkEy"), "$what: Decent's record")
    }

    @Test
    fun `a de1app shot file keeps its reading`() {
        assertTrue("drink_tds 8.5" in legacyShot && "drink_ey 20.5" in legacyShot)
        val vm = vm()
        assertEquals("Imported 1 shot(s)", import(vm, legacyShot))
        assertEverywhere(vm, ".shot")
    }

    @Test
    fun `a v2 shot file keeps its reading`() {
        val vm = vm()
        assertEquals("Imported 1 shot(s)", import(vm, v2Shot))
        assertEverywhere(vm, "v2")
    }

    @Test
    fun `Crema's history export keeps its reading`() {
        assertTrue("\"tds\":8.5" in cremaExport && "\"extractionYield\":20.5" in cremaExport)
        val vm = vm()
        assertEquals("Imported 1 shot(s)", import(vm, cremaExport))
        assertEverywhere(vm, "crema/v1")
    }

    @Test
    fun `an edit, a pull and a restore keep the reading`() {
        val vm = vm()
        import(vm, v2Shot)
        val id = VmHarness.rows(vm).single().id

        vm.updateShot(id, 5, "Edited")
        VmHarness.idleUntil("the edit") { VmHarness.rows(vm).single().notes == "Edited" }
        assertEverywhere(vm, "a History edit")

        VmHarness.library(vm).applyRemoteShot(id, ShotPatch(tags = listOf("washed"), remoteVersion = 1_700_000_123), PulledParts())
        VmHarness.idleUntil("the pull") { VmHarness.rows(vm).single().tags == listOf("washed") }
        assertEverywhere(vm, "a Visualizer pull")

        val backup = assertNotNull(VmHarness.backupBytes(vm))
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        assertEquals("Edited", VmHarness.rows(vm).single().notes)
        assertEverywhere(vm, "a restore")
    }

    /** A Crema export carries the shot's id; a `.shot` or v2 file has none, so each import is a shot of its own. */
    @Test
    fun `the same file again is skipped only when it carries the shot's id`() {
        val vm = vm()
        import(vm, cremaExport)
        assertEquals("Imported 0 shot(s)", import(vm, cremaExport))
        import(vm, v2Shot)
        assertEquals("Imported 1 shot(s)", import(vm, v2Shot))
        import(vm, legacyShot)
        assertEquals("Imported 1 shot(s)", import(vm, legacyShot))
        assertEquals(5, VmHarness.rows(vm).size)
    }
}
