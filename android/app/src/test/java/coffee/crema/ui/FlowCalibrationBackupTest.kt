package coffee.crema.ui

import coffee.crema.history.StoredShot
import coffee.crema.history.rows
import coffee.crema.history.wholeFrom
import coffee.crema.maintenance.defaultMaintenanceState
import coffee.crema.settings.AppPrefs
import coffee.crema.visualizer.DEFAULT_VISUALIZER_SYNC_PREFS
import coffee.crema.visualizer.storedShotFromBackupJson
import coffee.crema.visualizer.wireShotJson
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * Flow calibration, measure only (#673), on Android: the ledger rides a backup
 * and comes back out of it; a shot keeps the multiplier it ran with through a
 * backup (never an upload); the detail line reads it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [35])
class FlowCalibrationBackupTest {
    private val json = coreJson
    private val now = 1_790_000_000_000
    private val ledger = """{"machines":{"1790":{"rows":[],"nextSeq":3,"checks":{}}}}"""

    private fun snapshot(flowCalibration: String?, shots: List<StoredShot> = emptyList()) = BackupSnapshot(
        customs = emptyList(),
        full = wholeFrom(shots),
        state = MainUiState(maintenance = defaultMaintenanceState(now)),
        pinned = emptySet(),
        hidden = emptySet(),
        prefs = AppPrefs(),
        visualizerPrefs = DEFAULT_VISUALIZER_SYNC_PREFS,
        userRecipes = emptyList(),
        shots = shots.rows(),
        flowCalibration = flowCalibration,
    )

    @Test
    fun `the ledger rides a backup and parses back out`() {
        val jsonl = backupBundleJsonl(snapshot(ledger), json, now, "test", "Android test").jsonl
        assertTrue(jsonl.contains("\"kind\":\"flowCalibration\""), jsonl)
        val parsed = parseBackupBytes(jsonl.toByteArray(), json, now)
        assertEquals<Any?>(json.parseToJsonElement(ledger), parsed.flowCalibration)
        // No ledger, no line.
        val plain = backupBundleJsonl(snapshot(null), json, now, "test", "Android test").jsonl
        assertTrue(!plain.contains("flowCalibration"))
        assertNull(parseBackupBytes(plain.toByteArray(), json, now).flowCalibration)
    }

    @Test
    fun `a shot keeps its multiplier through a backup and never uploads it`() {
        val shot = StoredShot(id = "shot:fc", completedAtMs = now, durationMs = 28_000, flowMultiplier = 1.06f)
        val backup = wireShotJson(shot, forBackup = true)
        assertEquals(JsonPrimitive(1.06f), backup["flowMultiplier"])
        assertEquals(1.06f, storedShotFromBackupJson(backup, json)?.flowMultiplier)
        assertNull(wireShotJson(shot)["flowMultiplier"], "an upload never carries it")
        assertNull(storedShotFromBackupJson(wireShotJson(shot.copy(flowMultiplier = null), forBackup = true), json)?.flowMultiplier)
    }

    @Test
    fun `the detail line shows two decimals and nothing when unknown`() {
        assertEquals("Flow ×1.06", flowMultiplierLine(1.0625f))
        assertNull(flowMultiplierLine(null))
    }

    @Test
    fun `a shot keeps its estimate model through a backup and never uploads it (#675)`() {
        val shot = StoredShot(id = "shot:em", completedAtMs = now, durationMs = 28_000, estimatedYieldG = 35f, estimateModelShots = 12)
        val backup = wireShotJson(shot, forBackup = true)
        assertEquals(JsonPrimitive(12), backup["estimateModelShots"])
        assertEquals(12, storedShotFromBackupJson(backup, json)?.estimateModelShots)
        assertNull(wireShotJson(shot)["estimateModelShots"], "an upload never carries it")
        val none = wireShotJson(shot.copy(estimateModelShots = null), forBackup = true)
        assertNull(none["estimateModelShots"], "omitted when absent")
        assertNull(storedShotFromBackupJson(none, json)?.estimateModelShots)
    }
}
