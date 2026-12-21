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

    /** The shots it holds, as that build saved them: each machine shot's profile a built-in, as the core captures it. */
    fun shots(): List<StoredShot> {
        val builtins = (coreJson.parseToJsonElement(coffee.crema.core.builtinCremaProfiles()) as JsonArray)
            .map { coreJson.parseToJsonElement(coffee.crema.core.cremaProfileToWire(it.toString())) as JsonObject }
        return HistoryFixtures.rows(ROWS, samplesPer = 24, start = 1_790_000_000_000L).mapIndexed { i, s ->
            if (s.profile == null) s else s.copy(profile = builtins[i % builtins.size])
        }
    }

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
        got.samples != expected.samples -> "${expected.id}: curve (${got.samples.size} samples, ${expected.samples.size} expected)"
        got.profile != expected.profile -> "${expected.id}: profile"
        got.brewSeries != expected.brewSeries -> "${expected.id}: brew series"
        else -> HistoryRowUpgrade.diff(bare(got), bare(expected))?.let { "${expected.id}: $it" }
    }

    private fun bare(s: StoredShot) = s.copy(samples = emptyList(), profile = null, brewSeries = null)
}
