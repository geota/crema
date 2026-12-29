package coffee.crema.diag

import android.content.Context
import android.os.Build
import coffee.crema.BuildConfig
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import kotlin.system.exitProcess

/**
 * Captures uncaught JVM/Kotlin exceptions — including Rust panics that UniFFI
 * re-throws as Kotlin exceptions — into a plain-text report the user can copy or
 * share. No auto-upload; sharing is always user-initiated (matches the Terms).
 *
 * A pure native crash (a SIGSEGV in the BLE `.so`) can't be caught here — the
 * process is simply gone; [SafeMode]'s boot marker breaks that loop, and Play
 * Vitals / `adb logcat` carry the native trace.
 */
object CrashReporter {
    private fun dir(ctx: Context) = File(ctx.filesDir, "diag").apply { mkdirs() }
    private fun reportFile(ctx: Context) = File(dir(ctx), "last-crash.txt")
    private fun rustLog(ctx: Context) = File(dir(ctx), "rust-panic.log")

    /** The path the Rust panic hook appends to — see `installPanicLogger`. */
    fun rustPanicLogPath(ctx: Context): String = rustLog(ctx).absolutePath

    /** Install the default uncaught-exception handler. Call once, early. */
    fun install(ctx: Context) {
        val app = ctx.applicationContext
        val prev = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
            runCatching { writeReport(app, thread, throwable) } // never throw from the handler
            // Let the OS still crash normally so Android (and Play Vitals) see it.
            if (prev != null) prev.uncaughtException(thread, throwable) else exitProcess(2)
        }
    }

    /** The pending crash report, or null when the last session exited cleanly. */
    fun pending(ctx: Context): String? =
        reportFile(ctx).takeIf { it.exists() }?.let { runCatching { it.readText() }.getOrNull() }

    /** Clear the report + the Rust panic log once the user has seen them. */
    fun clear(ctx: Context) {
        runCatching { reportFile(ctx).delete() }
        runCatching { rustLog(ctx).writeText("") }
    }

    /** Erase all data: every crash report and the Rust panic log. The names that stayed. */
    fun erase(ctx: Context): List<String> =
        listOf(reportFile(ctx), File(dir(ctx), "last-crash.txt.tmp"), rustLog(ctx))
            .filterNot { runCatching { it.delete() || !it.exists() }.getOrDefault(false) }
            .map { "diag/${it.name}" }

    /**
     * A user-shareable diagnostics snapshot built on demand — for a bug report
     * when the app *misbehaved* but didn't crash (so there's no pending report).
     * Same shape as a crash report, minus the exception. No personal data.
     */
    fun diagnostics(ctx: Context): String =
        composeReport(ctx, title = "diagnostics", trigger = "manual snapshot", exception = null)

    private fun writeReport(ctx: Context, thread: Thread, e: Throwable) {
        val report = composeReport(
            ctx,
            title = "crash report",
            trigger = "uncaught exception on thread \"${thread.name}\"",
            exception = e.stackTraceToString(),
        )
        // tmp + rename = atomic; a half-written report is never surfaced.
        val tmp = File(dir(ctx), "last-crash.txt.tmp")
        tmp.writeText(report)
        tmp.renameTo(reportFile(ctx))
    }

    /** The shared report body — a crash passes its [exception]; a manual snapshot doesn't. */
    private fun composeReport(ctx: Context, title: String, trigger: String, exception: String?): String {
        val ts = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss'Z'", Locale.US)
            .apply { timeZone = TimeZone.getTimeZone("UTC") }
            .format(Date())
        val rust = rustLog(ctx)
            .takeIf { it.exists() }
            ?.let { runCatching { it.readText() }.getOrNull() }
            ?.takeIf { it.isNotBlank() }
        val recent = DiagLog.snapshot()
        // The last completed shot's frozen event trail. Survives the process,
        // so it is still here when a user reports a shot problem hours later
        // and after an app restart (geota/crema#56).
        val lastShot = ShotDiag.snapshot(ctx)
        return buildString {
            appendLine("=== Crema $title ===")
            appendLine("app:     ${BuildConfig.VERSION_NAME} (sha ${BuildConfig.GIT_SHA}, ${BuildConfig.BUILD_TYPE})")
            appendLine(
                "device:  ${Build.MODEL} · ${Build.MANUFACTURER} · " +
                    "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})",
            )
            appendLine("hw:      ${Build.HARDWARE} · board ${Build.BOARD} · ${Build.SUPPORTED_ABIS.joinToString(",")}")
            appendLine("bt:      ${btSummary(ctx)}")
            appendLine("time:    $ts")
            appendLine("trigger: $trigger")
            if (exception != null) {
                appendLine()
                appendLine("-- exception --")
                appendLine(exception.trim())
            }
            if (rust != null) {
                appendLine()
                appendLine("-- rust panic --")
                appendLine(rust.trim())
            }
            // How the processes before this one ended, a native crash included.
            val exits = runCatching { ProcessExits.reportLines(ctx) }.getOrDefault(emptyList())
            if (exits.isNotEmpty()) {
                appendLine()
                appendLine("-- process exits (newest first) --")
                exits.forEach { appendLine(it) }
            }
            // BEFORE the rolling log: for a shot-behaviour report this is the
            // section that answers the question, and it is the one part that
            // hasn't scrolled away by the time the user presses Copy.
            if (lastShot != null) {
                appendLine()
                appendLine(lastShot.trim())
            }
            // How the last reconnects went, phase by phase — the "it takes a
            // while to reconnect" report answers itself here.
            val reconnects = runCatching { ReconnectTimelines.snapshotLines() }.getOrDefault(emptyList())
            if (reconnects.isNotEmpty()) {
                appendLine()
                appendLine("-- reconnect timelines (newest first) --")
                reconnects.forEach { appendLine(it) }
            }
            appendLine()
            appendLine("-- recent log (last ${recent.size} lines) --")
            recent.forEach { appendLine(it) }
        }
    }

    /** BLE-stack characteristics for bug reports — how capable/modern the chip is,
     *  which correlates with connect flakiness (GATT 133) on cheap combo chips.
     *  No personal data: never the adapter name or MAC (those need a permission and
     *  Android returns a fake MAC anyway). Wrapped so a hostile OEM stack can't take
     *  the whole diagnostics dump down with it. */
    private fun btSummary(ctx: Context): String = runCatching {
        val a = (ctx.getSystemService(Context.BLUETOOTH_SERVICE) as? android.bluetooth.BluetoothManager)?.adapter
        if (a == null) {
            "no adapter"
        } else {
            "enabled=${a.isEnabled}" +
                " · le2M=${a.isLe2MPhySupported}" +
                " · leCoded=${a.isLeCodedPhySupported}" +
                " · extAdv=${a.isLeExtendedAdvertisingSupported}" +
                " · offloadFilter=${a.isOffloadedFilteringSupported}" +
                " · offloadBatch=${a.isOffloadedScanBatchingSupported}"
        }
    }.getOrElse { "unavailable (${it.javaClass.simpleName})" }
}
