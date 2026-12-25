package coffee.crema.ui

/**
 * How this device's stored data is doing, the part of [MainUiState] (#880) the
 * banners, Settings › Data and the restore dialogs show: the history's store,
 * the space left, the backups being built or due, and a restore waiting on the
 * user. The data itself is elsewhere ([MainUiState.history], the library).
 * Read through [MainUiState]'s same-named getters; written as
 * `it.copy(storedData = it.storedData.copy(...))`.
 */
data class StoredDataUi(
    /** A planned restore waiting on the user's yes: the report. */
    val restoreReport: RestoreReportUi? = null,
    /** A restore a kill left part-way, by its backup's name: the notice with Dismiss. */
    val interruptedRestore: String? = null,
    /** Non-null when a store file was unreadable at load and was kept aside
     *  ("Couldn't read your shot history; …") — MainActivity shows it once in an
     *  action snackbar whose "Share" sends the kept-aside copies. */
    val keptAsideNotice: String? = null,
    /** The stores whose saves are being refused: the banner stays up for these. */
    val refusedStores: List<coffee.crema.persist.RefusedStore> = emptyList(),
    /** The shot history's rows have landed (#310 P3a `ui.historyLoaded`): until
     *  then History shows a skeleton, never the empty state. */
    val historyLoaded: Boolean = false,
    /** How the history's store is: a banner for lost or unavailable. */
    val historyHealth: coffee.crema.history.HistoryHealth = coffee.crema.history.HistoryHealth.LOADING,
    /** A lost store's choices: snapshot and old copy, with their dates and counts. */
    val historyLost: coffee.crema.history.LostChoices? = null,
    /** Why the history's store wouldn't open, or its migration failed (Settings). */
    val historyError: String? = null,
    /** Why the move to `history.db` didn't finish this launch (#310 A5), or null: Settings says so, and it tries again at the next launches. */
    val historyFlipError: String? = null,
    /** A newer Crema wrote the history: this one can't open it, or only reads it. */
    val historyTooNew: Boolean = false,
    /** Shots whose row or curve couldn't be saved: a lasting banner while any remain. */
    val historyUnsaved: Set<String> = emptySet(),
    /** How full the device is (#310 P6a): a notice when getting full, a lasting banner when nearly full. */
    val storageLevel: coffee.crema.history.StorageLevel = coffee.crema.history.StorageLevel.OK,
    /** The getting-full notice was dismissed; it comes back only after the space recovers and runs low again. */
    val storageNoticeDismissed: Boolean = false,
    /** When this device last saved a backup file (a Drive copy is [MainUiState.drive]'s), for the backup reminder (#619). */
    val fileBackupAtMs: Long? = null,
    /** When the backup reminder was last dismissed. */
    val backupReminderDismissedAtMs: Long? = null,
    /**
     * Free up space's backup is built and waits for the user to pick where to
     * save it (#310 P6a, REVIEW-440 B1): the suggested file name. The save
     * picker opens for it; nothing is deleted until the file is written.
     */
    val freeUpSave: String? = null,
    /**
     * The restore report's "Back up first" file is built and waits for the
     * user to pick where to save it (#608): the suggested file name. The save
     * picker opens for it; the report says whether it was saved.
     */
    val restoreSave: String? = null,
    /** Free up space is backing up or deleting: the dialog's Delete stays disarmed. */
    val freeUpRunning: Boolean = false,
    /** The backups being built, by kind, with how far each is (#310 P2a). */
    val backupProgress: Map<BackupKind, BackupProgress> = emptyMap(),
)
