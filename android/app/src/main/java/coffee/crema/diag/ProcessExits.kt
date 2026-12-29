package coffee.crema.diag

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.system.OsConstants
import java.time.Instant
import java.time.temporal.ChronoUnit

/** Android's own record of how Crema's processes ended. */
object ProcessExits {
    /** API 37.0 and 37.1 report a memory-limit kill as OTHER, with this in the
     *  description; 37.2 has a reason of its own for it. */
    private const val MEMORY_LIMITER = "MemoryLimiter"

    /** Newest first; empty when Android has none or won't say. */
    private fun records(ctx: Context, max: Int = 0): List<ApplicationExitInfo> = runCatching {
        ctx.getSystemService(ActivityManager::class.java).getHistoricalProcessExitReasons(null, 0, max)
    }.getOrDefault(emptyList())

    /**
     * Whether the process that was running at [sinceMs] ended through no fault
     * of its own. False when Android has no record of its end. [pid] is null
     * when it isn't known: then the first end of the app's main process after
     * [sinceMs] is it, as only one runs at a time.
     */
    fun endedInnocently(ctx: Context, sinceMs: Long, pid: Int?): Boolean {
        val end = records(ctx)
            .filter { it.processName == ctx.packageName && it.timestamp >= sinceMs && (pid == null || it.pid == pid) }
            .minByOrNull { it.timestamp }
        return end != null && isInnocent(ctx, end)
    }

    /** The reasons known not to be Crema's fault. Everything else is a failure,
     *  including unknown reasons and ones a later Android adds. */
    private fun isInnocent(ctx: Context, end: ApplicationExitInfo): Boolean = when (end.reason) {
        // A swipe from recents, a force stop, and before Android 14 an update.
        ApplicationExitInfo.REASON_USER_REQUESTED,
        ApplicationExitInfo.REASON_USER_STOPPED,
        ApplicationExitInfo.REASON_PACKAGE_UPDATED,
        ApplicationExitInfo.REASON_PACKAGE_STATE_CHANGE,
        ApplicationExitInfo.REASON_PERMISSION_CHANGE,
        ApplicationExitInfo.REASON_LOW_MEMORY,
        ApplicationExitInfo.REASON_FREEZER,
        ApplicationExitInfo.REASON_DEPENDENCY_DIED,
        -> true
        ApplicationExitInfo.REASON_OTHER -> end.description?.contains(MEMORY_LIMITER) != true
        // How a device that can't report LOW_MEMORY reports it.
        ApplicationExitInfo.REASON_SIGNALED ->
            end.status == OsConstants.SIGKILL && !ActivityManager.isLowMemoryKillReportSupported()
        else -> false
    }

    /** The last few ends for a bug report, newest first. No traces. */
    fun reportLines(ctx: Context): List<String> = records(ctx, max = 5).map { end ->
        "${Instant.ofEpochMilli(end.timestamp).truncatedTo(ChronoUnit.SECONDS)} pid ${end.pid}" +
            " · ${reasonName(end.reason)} · status ${end.status} · importance ${end.importance}" +
            end.description?.let { " · ${it.replace('\n', ' ').take(200)}" }.orEmpty()
    }

    private fun reasonName(reason: Int): String = when (reason) {
        ApplicationExitInfo.REASON_EXIT_SELF -> "exit self"
        ApplicationExitInfo.REASON_SIGNALED -> "signaled"
        ApplicationExitInfo.REASON_LOW_MEMORY -> "low memory"
        ApplicationExitInfo.REASON_CRASH -> "crash"
        ApplicationExitInfo.REASON_CRASH_NATIVE -> "native crash"
        ApplicationExitInfo.REASON_ANR -> "ANR"
        ApplicationExitInfo.REASON_INITIALIZATION_FAILURE -> "initialization failure"
        ApplicationExitInfo.REASON_PERMISSION_CHANGE -> "permission change"
        ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "excessive resource usage"
        ApplicationExitInfo.REASON_USER_REQUESTED -> "user requested"
        ApplicationExitInfo.REASON_USER_STOPPED -> "user stopped"
        ApplicationExitInfo.REASON_DEPENDENCY_DIED -> "dependency died"
        ApplicationExitInfo.REASON_OTHER -> "other"
        ApplicationExitInfo.REASON_FREEZER -> "freezer"
        ApplicationExitInfo.REASON_PACKAGE_STATE_CHANGE -> "package state change"
        ApplicationExitInfo.REASON_PACKAGE_UPDATED -> "package updated"
        else -> "reason $reason"
    }
}
