package coffee.crema

import android.app.Application
import coffee.crema.core.installPanicLogger
import coffee.crema.diag.CrashReporter
import coffee.crema.ui.MainViewModel

/**
 * App entry point — installs crash diagnostics before anything else runs, and
 * owns the session ([SessionOwner]).
 *
 * Order matters: the Rust panic hook and the JVM uncaught-exception handler go
 * in first, so a crash anywhere downstream (FFI load, BLE auto-connect, the UI)
 * is captured. The safe-mode boot marker + recovery gate live in
 * `MainActivity` — they need the Activity to show the recovery screen before
 * auto-connect runs.
 *
 * The session ([MainViewModel]) lives in this Application's view model store,
 * not the activity's, so a destroy that isn't a quit (system reclaim, "Don't
 * keep activities") no longer ends it or runs sleep-on-quit. `MainActivity`
 * ends it with [SessionEnd.Quit] on a real finish.
 */
class CremaApplication : Application(), SessionOwner {
    private val sessions = SessionHolder(this)

    override val viewModelStore get() = sessions.viewModelStore

    override fun session(mode: SessionMode): MainViewModel = sessions.session(mode)

    override fun liveSession(): MainViewModel? = sessions.liveSession()

    override fun startHeadless(): MainViewModel? = sessions.startHeadless()

    override fun endSession(reason: SessionEnd) = sessions.endSession(reason)

    override fun startWindow(reason: coffee.crema.headless.WindowReason): Boolean = sessions.startWindow(reason)

    override fun taskRemoved(): Boolean = sessions.taskRemoved()

    override fun onCreate() {
        super.onCreate()
        // Rust side: panics get their file:line + backtrace logged (even the
        // ones UniFFI catches and rethrows). Wrapped — a failed `.so` load must
        // not itself brick boot.
        runCatching { installPanicLogger(CrashReporter.rustPanicLogPath(this)) }
        // JVM side: uncaught Kotlin/Java exceptions, incl. UniFFI-rethrown panics.
        CrashReporter.install(this)
    }
}
