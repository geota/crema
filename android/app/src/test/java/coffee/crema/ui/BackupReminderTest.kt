package coffee.crema.ui

import coffee.crema.core.ShotSpan
import coffee.crema.drive.DriveSync
import coffee.crema.drive.autoBackupDue
import kotlinx.serialization.json.Json
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * When a backup is due (#619): the core's rules, whose vectors run in
 * ConformanceTest. This checks the inputs Android collects: the last backup
 * of any kind, the dismissal and the history's span, and DriveSync's cadence.
 */
class BackupReminderTest {
    private val day = 24L * 60 * 60 * 1000
    private val now = 1_795_000_000_000L

    private fun history(newestDaysAgo: Long, oldestDaysAgo: Long) =
        HistoryState(count = 2, newestAtMs = now - newestDaysAgo * day, oldestAtMs = now - oldestDaysAgo * day)

    @Test
    fun `the last backup is the newer of a file and a Drive copy`() {
        val ui = MainUiState(storedData = StoredDataUi(fileBackupAtMs = now - 20 * day), drive = DriveSync.UiState(lastBackupAtMs = now - 3 * day))
        assertEquals(now - 3 * day, ui.backupReminderInput(now).lastBackupAtMs)
        assertEquals(now - 20 * day, MainUiState(storedData = StoredDataUi(fileBackupAtMs = now - 20 * day)).backupReminderInput(now).lastBackupAtMs)
        assertNull(MainUiState().backupReminderInput(now).lastBackupAtMs)
    }

    @Test
    fun `the span is the history's newest and oldest shot`() {
        assertEquals(ShotSpan(now - day, now - 30 * day), MainUiState(history = history(1, 30)).backupReminderInput(now).shots)
        assertNull(MainUiState().backupReminderInput(now).shots)
    }

    @Test
    fun `due after 14 days with newer shots, whichever backup was last`() {
        assertFalse(backupReminderDue(MainUiState().backupReminderInput(now)), "no shots")
        assertTrue(backupReminderDue(MainUiState(history = history(0, 14)).backupReminderInput(now)), "never backed up")
        assertFalse(backupReminderDue(MainUiState(history = history(0, 13)).backupReminderInput(now)))
        val stale = MainUiState(history = history(1, 60), storedData = StoredDataUi(fileBackupAtMs = now - 14 * day))
        assertTrue(backupReminderDue(stale.backupReminderInput(now)))
        assertFalse(backupReminderDue(stale.copy(drive = DriveSync.UiState(lastBackupAtMs = now - day)).backupReminderInput(now)), "a recent Drive copy")
        assertFalse(backupReminderDue(stale.copy(storedData = stale.storedData.copy(backupReminderDismissedAtMs = now - 13 * day)).backupReminderInput(now)), "dismissed")
    }

    @Test
    fun `the line says how long since the last backup`() {
        assertEquals(
            "Your last backup was 15 days ago, and there are new shots since. Back up to keep a copy.",
            backupReminderText(now - 15 * day - day / 2, now),
        )
        assertTrue(backupReminderText(null, now).startsWith("Crema doesn’t know of a backup of your shots."))
    }

    @Test
    fun `the automatic copy waits a day, or a week`() {
        val json = Json
        assertTrue(autoBackupDue(json, now, null, weekly = false))
        assertFalse(autoBackupDue(json, now, now - day + 1, weekly = false))
        assertTrue(autoBackupDue(json, now, now - day, weekly = false))
        assertFalse(autoBackupDue(json, now, now - 7 * day + 1, weekly = true))
        assertTrue(autoBackupDue(json, now, now - 7 * day, weekly = true))
        assertFalse(autoBackupDue(json, now, now + day, weekly = false), "a clock behind the last attempt")
    }
}
