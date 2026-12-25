package coffee.crema.ui

import android.content.Context
import coffee.crema.core.BackupReminderInput
import coffee.crema.core.ShotSpan
import kotlinx.serialization.builtins.serializer

/*
 * The backup reminder (#619): the core's `backup_reminder_due`, the rule web
 * reads too. It asks for a backup once the last one (a file or a Drive copy)
 * is 14 days old and there are newer shots; never backed up, the clock starts
 * at the oldest shot; Dismiss puts it off for as long again. A failed core
 * call (never expected: the input is this app's own type) shows nothing. The
 * automatic Drive copy's `auto_backup_due` is in DriveSync.
 */

/** Whether the backup reminder shows for [input]. */
fun backupReminderDue(input: BackupReminderInput): Boolean = runCatching {
    coreJson.decodeFromString(
        Boolean.serializer(),
        coffee.crema.core.backupReminderDueJson(coreJson.encodeToString(BackupReminderInput.serializer(), input)),
    )
}.getOrDefault(false)

/** The reminder's input for the state on screen at [nowMs]: the last backup of any kind. */
fun MainUiState.backupReminderInput(nowMs: Long): BackupReminderInput = BackupReminderInput(
    nowMs = nowMs,
    lastBackupAtMs = listOfNotNull(fileBackupAtMs, drive.lastBackupAtMs).maxOrNull(),
    dismissedAtMs = backupReminderDismissedAtMs,
    shots = history.newestAtMs?.let { newest -> history.oldestAtMs?.let { ShotSpan(newest, it) } },
)

/** The reminder's line: how long since the last backup, or that none is known
 *  (v0.13.0 and earlier didn't note a saved file, so one may exist). */
fun backupReminderText(lastBackupAtMs: Long?, nowMs: Long): String {
    if (lastBackupAtMs == null) {
        return "Crema doesn’t know of a backup of your shots. If you don’t have one, they’re only on this device. Back up to keep a copy."
    }
    val days = ((nowMs - lastBackupAtMs) / DAY_MS).coerceAtLeast(0)
    return "Your last backup was $days days ago, and there are new shots since. Back up to keep a copy."
}

private const val DAY_MS = 24L * 60 * 60 * 1000

/** When this device last saved a backup file, and when the reminder was dismissed: per device, not in backups. */
internal class BackupStamps(context: Context) {
    private val prefs = context.getSharedPreferences("crema.backup", Context.MODE_PRIVATE)

    val fileBackupAtMs: Long? get() = prefs.getLong(FILE_AT, -1).takeIf { it >= 0 }
    val reminderDismissedAtMs: Long? get() = prefs.getLong(DISMISSED_AT, -1).takeIf { it >= 0 }

    fun noteFileBackup(atMs: Long) = prefs.edit().putLong(FILE_AT, atMs).apply()
    fun noteDismissed(atMs: Long) = prefs.edit().putLong(DISMISSED_AT, atMs).apply()

    private companion object {
        const val FILE_AT = "fileBackupAtMs"
        const val DISMISSED_AT = "reminderDismissedAtMs"
    }
}
