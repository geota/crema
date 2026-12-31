package coffee.crema.history

import coffee.crema.ui.coreJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import java.io.File
import java.util.zip.ZipInputStream
import kotlin.test.assertNotNull

/**
 * A stage-2 history of flat rows, as the build before the row upgrade
 * (#1262) left it: `history-flat-v1.zip`, the files under `filesDir`
 * ([HistoryRowUpgradeTest] writes it). Invented names only.
 */
object FlatHistoryFixture {
    const val ROWS = 24

    /**
     * The shots it holds, as that build saved them: each machine shot's
     * profile a built-in of that build, as the core captures it: 16 have
     * changed since (X102), and a stored shot keeps the one it ran. Every sixth curve is in an
     * older build's form: no frame numbers, and a scale and resistance
     * reading 0 at the start.
     */
    fun shots(): List<StoredShot> {
        val before = (coreJson.parseToJsonElement(File("../../core/de1-domain/tests/fixtures/doubled-first-step-profiles.json").readText()) as JsonArray)
            .map { coreJson.parseToJsonElement(coffee.crema.core.cremaProfileToWire(coffee.crema.core.cremaProfileFromWire(it.toString()))) as JsonObject }
            .associateBy { it["id"] }
        val builtins = (coreJson.parseToJsonElement(coffee.crema.core.builtinCremaProfiles()) as JsonArray)
            .map { coreJson.parseToJsonElement(coffee.crema.core.cremaProfileToWire(it.toString())) as JsonObject }
            .map { before[it["id"]] ?: it }
        return HistoryFixtures.rows(ROWS, samplesPer = 24, start = 1_790_000_000_000L).mapIndexed { i, shot ->
            // That build kept no TDS or extraction yield (#767).
            val s = shot.copy(tds = null, extractionYield = null)
            val profiled = if (s.profile == null) s else s.copy(profile = builtins[i % builtins.size])
            if (i % 6 != 3) profiled else profiled.copy(samples = profiled.samples.mapIndexed { k, x -> oldForm(x, k == 0) })
        }
    }

    private fun oldForm(s: coffee.crema.ui.TelemetrySample, first: Boolean) = s.copy(
        frameNumber = null,
        weight = if (first) 0f else s.weight,
        weightFlow = if (first) 0f else s.weightFlow,
        resistance = if (first) 0f else s.resistance,
    )

    /** Its files into [filesDir], as a device holding it has them. */
    fun plant(filesDir: File) {
        val zip = assertNotNull(javaClass.classLoader?.getResourceAsStream("history-flat-v1.zip"), "the fixture")
        ZipInputStream(zip).use { z ->
            while (true) {
                val e = z.nextEntry ?: break
                File(filesDir, e.name).apply { parentFile?.mkdirs() }.writeBytes(z.readBytes())
            }
        }
    }

    /**
     * [got] against [expected]: its curve, profile, brew series and every
     * field but those the core's shape holds another way. Null when they
     * match, else what differs.
     */
    fun mismatch(got: StoredShot, expected: StoredShot): String? = when {
        // As the core's shape holds a sample (wireSample: frame null is 0, a channel at 0 is none).
        got.samples.map { coffee.crema.visualizer.wireSample(it) } != expected.samples.map { coffee.crema.visualizer.wireSample(it) } -> "${expected.id}: curve (${got.samples.size} samples, ${expected.samples.size} expected)"
        got.profile != expected.profile -> "${expected.id}: profile"
        got.brewSeries != expected.brewSeries -> "${expected.id}: brew series"
        else -> HistoryRowUpgrade.diff(bare(got), bare(expected))?.let { "${expected.id}: $it" }
    }

    private fun bare(s: StoredShot) = s.copy(samples = emptyList(), profile = null, brewSeries = null)

    /**
     * [got] holds [expected], shot for shot in order, by [mismatch]'s rules:
     * what the core's shape holds another way (the peaks it works out from
     * the curve, a rating of 0, a null for an empty list) aside.
     */
    fun assertSameShots(expected: List<StoredShot>, got: List<StoredShot>, what: String) {
        kotlin.test.assertEquals(expected.map { it.id }, got.map { it.id }, "$what: the shots")
        for ((e, g) in expected.zip(got)) mismatch(g, e)?.let { kotlin.test.fail("$what: $it") }
    }
}
