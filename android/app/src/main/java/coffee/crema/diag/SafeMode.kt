package coffee.crema.diag

import android.content.Context
import android.os.Process
import coffee.crema.persist.ResetRule
import coffee.crema.persist.SafeFile
import coffee.crema.persist.Store
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.SettingsStore
import kotlinx.serialization.json.Json
import java.io.File

/**
 * Breaks the startup crash *loop*. A saved DE1/scale drives an auto-connect on
 * launch; if that crashes — including a native crash [CrashReporter] can't catch
 * — the app re-crashes every launch and the user is bricked. A boot marker
 * written before the risky init and cleared once the app runs stably lets the
 * next launch detect "the last boot didn't stabilise" and pause auto-connect
 * behind the recovery screen so the user can reset the saved device.
 *
 * The marker only says that the boot didn't finish; Android's exit record
 * ([ProcessExits]) says why. One that the user, an update or the system ended is
 * no crash. With no record, it counts as one.
 */
object SafeMode {
    private val json = Json {
        ignoreUnknownKeys = true
        coerceInputValues = true
    }

    // Evaluate the marker once per PROCESS, so a config-change re-`onCreate`
    // (rotation) doesn't re-trigger safe mode after the user dismissed it.
    @Volatile private var bootEvaluated = false
    @Volatile private var wasStalled = false

    private fun dir(ctx: Context) = File(ctx.filesDir, "diag").apply { mkdirs() }
    private fun marker(ctx: Context) = File(dir(ctx), "boot-in-progress")

    /**
     * Call once, early in `onCreate`, before any auto-connect. Returns true when
     * an earlier boot wrote a marker it never cleared and its process failed (in
     * any way) before stabilising. Otherwise marks this boot. A failed boot's
     * marker stays until the user has answered ([gatePassed]): this process does
     * nothing risky before that, so its own end must not hide the failure.
     */
    fun beginBoot(ctx: Context): Boolean {
        if (bootEvaluated) return wasStalled
        wasStalled = marker(ctx).exists() && !endedInnocently(ctx)
        if (!wasStalled) markBoot(ctx)
        bootEvaluated = true
        return wasStalled
    }

    /** The session may start after all: from here on a crash is this process's. */
    fun gatePassed(ctx: Context) {
        if (!wasStalled) return
        wasStalled = false
        markBoot(ctx)
    }

    /** The marker: when, and by which process (versions before 2026-12-28 wrote only the time). */
    private fun markBoot(ctx: Context) {
        runCatching {
            SafeFile.write(marker(ctx), "${System.currentTimeMillis()} ${Process.myPid()}", keepBackup = false)
        }
    }

    private fun endedInnocently(ctx: Context): Boolean {
        val parts = runCatching { marker(ctx).readText().trim().split(' ') }.getOrNull() ?: return false
        val at = parts[0].toLongOrNull() ?: return false
        val pid = parts.getOrNull(1)?.let { it.toIntOrNull() ?: return false }
        return ProcessExits.endedInnocently(ctx, sinceMs = at, pid = pid)
    }

    /** Test-only: forget this process's evaluation, as a new process would. */
    internal fun resetForTest() {
        bootEvaluated = false
        wasStalled = false
    }

    /** Call once the app has run stably (a few seconds past the first frame). */
    fun bootStable(ctx: Context) {
        runCatching { marker(ctx).delete() }
    }

    /**
     * The "Reset device" unbrick: each store the registry says forgets its remembered
     * devices ([ResetRule.FORGETS_DEVICES]) does, so the next launch doesn't auto-connect;
     * every other store, and every other pref, stays. Suspends (file IO) — it must complete
     * before the ViewModel reads prefs on construction.
     */
    suspend fun resetDevices(ctx: Context) {
        for (store in Store.entries) {
            if (store.reset == ResetRule.FORGETS_DEVICES) forgetDevices(ctx, store)
        }
    }

    private suspend fun forgetDevices(ctx: Context, store: Store) {
        check(store == Store.SETTINGS) { "$store has no remembered devices to forget" }
        val settings = SettingsStore(ctx.applicationContext, json)
        settings.save(withoutRememberedDevices(settings.load()))
    }

    /** [prefs] with no device left that connects at launch: the DE1, both scales, the grinder and the thermometer (#1146). */
    internal fun withoutRememberedDevices(prefs: AppPrefs): AppPrefs =
        prefs.copy(de1Address = null, scaleAddress = null, doseScaleAddress = null, grinderAddress = null, thermometerAddress = null)
}
