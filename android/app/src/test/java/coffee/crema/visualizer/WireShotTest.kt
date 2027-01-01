package coffee.crema.visualizer

import coffee.crema.core.ShotBean
import coffee.crema.history.StoredShot
import coffee.crema.history.beanLabel
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Pure-JVM tests for the shot → Visualizer wire assembler. No device / FFI: the
 * assembler is plain Kotlin + kotlinx.serialization. Covers issue 06 — the bean
 * snapshot (roaster / roast date / roast level) is the single source for both the
 * wire and the "Roaster · Name" display ([beanLabel]).
 */
class WireShotTest {
    // A runtime UByte: a literal `7.toUByte()` trips a Kotlin const-evaluation
    // ICE (the "UByte const-eval gotcha"); routing through a fn keeps it non-const.
    private fun ub(n: Int): UByte = n.toUByte()

    private fun shotWithBean(bean: ShotBean?) =
        StoredShot(id = "shot:1", completedAtMs = 1_790_000_000_000, durationMs = 28_000, bean = bean)

    @Test
    fun `wire emits the full bean snapshot`() {
        val shot = shotWithBean(
            ShotBean(
                beanId = "bean:b3",
                name = "Monarch",
                roasterName = "Onyx Coffee Lab",
                roastedOn = "2026-05-20",
                roastLevel = ub(7),
                tags = listOf("daily"),
            ),
        )
        val bean = wireShotJson(shot)["bean"]!!.jsonObject
        assertEquals("Monarch", bean["name"]!!.jsonPrimitive.content)
        assertEquals("Onyx Coffee Lab", bean["roasterName"]!!.jsonPrimitive.content)
        // The two fields Android used to emit as null (issue 06).
        assertEquals("2026-05-20", bean["roastedOn"]!!.jsonPrimitive.content)
        assertEquals(7, bean["roastLevel"]!!.jsonPrimitive.int)
        assertEquals("bean:b3", bean["beanId"]!!.jsonPrimitive.content)
    }

    @Test
    fun `metadata beans is the flat label derived from the snapshot`() {
        val shot = shotWithBean(ShotBean(name = "Monarch", roasterName = "Onyx Coffee Lab"))
        val meta = wireShotJson(shot)["metadata"]!!.jsonObject
        assertEquals("Onyx Coffee Lab · Monarch", meta["beans"]!!.jsonPrimitive.content)
    }

    @Test
    fun `beanLabel derives Roaster dot Name from the canonical snapshot`() {
        assertEquals(
            "Onyx Coffee Lab · Monarch",
            shotWithBean(ShotBean(name = "Monarch", roasterName = "Onyx Coffee Lab")).beanLabel,
        )
        // Falls back to whichever part is present.
        assertEquals("Monarch", shotWithBean(ShotBean(name = "Monarch", roasterName = null)).beanLabel)
        assertNull(shotWithBean(null).beanLabel)
    }

    @Test
    fun `wire bean and metadata beans are null for a beanless shot`() {
        val wire = wireShotJson(shotWithBean(null))
        assertTrue(wire["bean"] is JsonNull)
        assertTrue(wire["metadata"]!!.jsonObject["beans"] is JsonNull)
    }

    @Test
    fun `shotFinalWeight falls back to the journal yield when there are no samples`() {
        val shot = StoredShot(id = "shot:4", completedAtMs = 1L, durationMs = 1L, yieldG = 36f)
        assertEquals(36f, shotFinalWeight(shot))
    }

    @Test
    fun `wire emits profileName and grinderModel when set (elvis-overwrite regression)`() {
        // These used `x?.let { put } ?: put(JsonNull)`, which always overwrote the
        // set value with null (put returns the previous value). Lock the fix.
        val shot = StoredShot(
            id = "shot:5",
            completedAtMs = 1L,
            durationMs = 1L,
            profileName = "Londinium Lever",
        )
        val wire = wireShotJson(shot.copy(grinderModel = "Niche Zero"))
        assertEquals("Londinium Lever", wire["profileName"]!!.jsonPrimitive.content)
        assertEquals("Niche Zero", wire["grinderModel"]!!.jsonPrimitive.content)
    }

    @Test
    fun `a pulled shot carries its Visualizer barista, blank as absent (final review 06 #1)`() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        fun wire(barista: String?) = kotlinx.serialization.json.buildJsonObject {
            put("id", kotlinx.serialization.json.JsonPrimitive("r-1"))
            put("clock", kotlinx.serialization.json.JsonPrimitive(1_700_000_000_000L))
            put("duration_ms", kotlinx.serialization.json.JsonPrimitive(30_000))
            put("barista", barista?.let { kotlinx.serialization.json.JsonPrimitive(it) } ?: JsonNull)
        }
        assertEquals("Ana", storedShotFromWire(wire(" Ana "), null, json)!!.barista)
        assertNull(storedShotFromWire(wire("  "), null, json)!!.barista)
        assertNull(storedShotFromWire(wire(null), null, json)!!.barista)
    }

    @Test
    fun `an estimated weight stop survives a backup round trip`() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        val shot = shotWithBean(null).copy(stopReason = "Weight", stopEstimated = true)
        val back = storedShotFromBackupJson(wireShotJson(shot, forBackup = true), json)!!
        assertEquals("Weight", back.stopReason)
        assertTrue(back.stopEstimated)
        val plain = storedShotFromBackupJson(wireShotJson(shot.copy(stopEstimated = false), forBackup = true), json)!!
        assertEquals(false, plain.stopEstimated)
    }

    /** A scale-button stop (#672) is stored as a manual stop, which older
     *  builds read, plus `stopByScaleButton`; it survives a backup. */
    @Test
    fun `a scale button stop survives a backup round trip`() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        val shot = shotWithBean(null).copy(stopReason = null, stopByScaleButton = true)
        val wire = wireShotJson(shot, forBackup = true)
        assertEquals(kotlinx.serialization.json.JsonPrimitive(true), wire["stopByScaleButton"])
        val back = storedShotFromBackupJson(wire, json)!!
        assertNull(back.stopReason)
        assertTrue(back.stopByScaleButton)
        val plain = storedShotFromBackupJson(wireShotJson(shot.copy(stopByScaleButton = false), forBackup = true), json)!!
        assertEquals(false, plain.stopByScaleButton)
    }

    /** What Crema did to the steps is the core's keys, kept by a backup and never uploaded. */
    @Test
    fun `the step facts survive a backup and stay out of an upload`() {
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        val facts = coffee.crema.history.StepFacts(
            stopByUser = true,
            stopTargetG = 36.5f,
            stepSkips = listOf(coffee.crema.core.StepSkip(1u, 4.2f), coffee.crema.core.StepSkip(2u)),
            firstStepGuard = true,
        )
        val shot = shotWithBean(null).copy(stepFacts = facts)
        val wire = wireShotJson(shot, forBackup = true)
        assertEquals("""[{"step":1,"grams":4.2},{"step":2}]""", wire["stepSkips"].toString())
        assertEquals(facts, storedShotFromBackupJson(wire, json)!!.stepFacts)
        val keys = listOf("stopByUser", "stopTargetG", "stepSkips", "firstStepGuard")
        assertTrue(keys.none { it in wireShotJson(shot, forBackup = false) })
        // None sent is not the same as not recorded.
        val none = shot.copy(stepFacts = coffee.crema.history.StepFacts(stepSkips = emptyList()))
        assertEquals(none.stepFacts, storedShotFromBackupJson(wireShotJson(none, forBackup = true), json)!!.stepFacts)
        assertTrue(keys.none { it in wireShotJson(shotWithBean(null), forBackup = true) })
    }

    @Test
    fun `the last shot card says the scale button stopped it`() {
        assertEquals("Scale button", coffee.crema.ui.stopText(coffee.crema.core.StopReason.ScaleButton))
        assertNull(coffee.crema.ui.stopIcon(coffee.crema.core.StopReason.ScaleButton))
        assertEquals("", coffee.crema.ui.stopText(coffee.crema.core.StopReason.Weight))
        assertEquals("\u2014", coffee.crema.ui.stopText(null))
    }
}
