package coffee.crema.ui

import coffee.crema.core.DeletedShot
import coffee.crema.history.wholeFrom
import coffee.crema.maintenance.defaultMaintenanceState
import coffee.crema.settings.AppPrefs
import coffee.crema.visualizer.DEFAULT_VISUALIZER_SYNC_PREFS
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The deleted-shots ledger in a backup (#944, X28), on Android: the envelope
 * carries it in the line's shape, the core writes the line, and a restore
 * reads the entries back out.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class, sdk = [35])
class DeletedShotsBackupTest {
    private val json = coreJson
    private val now = 1_790_000_000_000

    private fun snapshot(deletedShots: List<DeletedShot>) = BackupSnapshot(
        customs = emptyList(),
        full = wholeFrom(emptyList()),
        state = MainUiState(maintenance = defaultMaintenanceState(now)),
        pinned = emptySet(),
        hidden = emptySet(),
        prefs = AppPrefs(),
        visualizerPrefs = DEFAULT_VISUALIZER_SYNC_PREFS,
        userRecipes = emptyList(),
        deletedShots = deletedShots,
    )

    @Test
    fun `the ledger rides a backup and parses back out`() {
        val ledger = listOf(
            DeletedShot(completedAt = 1_700_000_123_000, beanName = "sample bag", deletedAt = 20),
            DeletedShot(completedAt = 1_700_000_456_000, beanName = "", deletedAt = 10),
        )
        val jsonl = backupBundleJsonl(snapshot(ledger), json, now, "test", "Android test").jsonl
        assertTrue(jsonl.contains("\"kind\":\"deletedShots\""), jsonl)
        assertEquals(ledger, parseBackupBytes(jsonl.toByteArray(), json, now).deletedShots)
        // No entries, no line.
        val plain = backupBundleJsonl(snapshot(emptyList()), json, now, "test", "Android test").jsonl
        assertTrue(!plain.contains("deletedShots"), plain)
        assertNull(parseBackupBytes(plain.toByteArray(), json, now).deletedShots)
    }
}
