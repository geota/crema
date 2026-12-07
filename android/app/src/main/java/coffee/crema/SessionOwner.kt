package coffee.crema

import android.app.Application
import android.util.Log
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import coffee.crema.diag.CrashReporter
import coffee.crema.diag.SafeMode
import coffee.crema.headless.WindowReason
import coffee.crema.ui.MainViewModel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** How a session was started; the [MainViewModel] reads it when it is built
 *  (session-holder deep dive §7.2). */
enum class SessionMode {
    /** For the activity: an app launch. */
    Activity,

    /** With no screen (a wake): foreground flags start false, the local
     *  network gate never asks, UI-only startup waits for the first foreground. */
    Headless,
}

/** Why a session ends ([SessionOwner.endSession]). */
enum class SessionEnd {
    /** The user quit Crema (a real finish of the activity): sleep-on-quit runs. */
    Quit,

    /** A headless window finished on its own: nobody quit, so sleep-on-quit is skipped. */
    HeadlessDone,
}

/**
 * Owns the process's one session, the [MainViewModel] graph, so that it
 * outlives any single activity (session-holder deep dive §7.1). The
 * Application implements this; [MainActivity][coffee.crema.ui.MainActivity]
 * takes its view model from here and ends the session only on a real finish.
 */
interface SessionOwner : ViewModelStoreOwner {
    /** The live session, built on first use. */
    fun session(mode: SessionMode): MainViewModel

    /** The live session, or null; never builds one. */
    fun liveSession(): MainViewModel?

    /**
     * The entry for a wake with no screen: the live session if there is one,
     * else a new [SessionMode.Headless] one. Null when the safe-mode gate
     * holds it back (a pending crash report, or a boot that didn't
     * stabilise): then no session is built and a notification says to open
     * Crema, so a start that crashes can't retry in the background.
     */
    fun startHeadless(): MainViewModel?

    /** End the live session, if there is one: its view model is cleared and
     *  the next [session] builds a new one. */
    fun endSession(reason: SessionEnd)

    /**
     * A headless window for [reason] (session-holder deep dive §7.3, #821),
     * on the live session if there is one (it may then only drop its own
     * leg at the end), else on a new [SessionMode.Headless] one it may end.
     * Call it inside the caller's background-start exemption: the keep-alive
     * starts in this call. False when the safe-mode gate held it back.
     */
    fun startWindow(reason: WindowReason): Boolean

    /**
     * Crema was swiped from recents. A quit, ending the session, unless an
     * unattended headless window runs (a [SessionMode.Headless] session that
     * nobody opened since): then it carries on (X38). Returns whether it was
     * a quit; both services stop themselves only then.
     */
    fun taskRemoved(): Boolean
}

/**
 * The [SessionOwner] behind [CremaApplication], separate so tests can host it
 * in an Application without the crash hooks. [app] is only used when the
 * session is built, so it may be handed over before the Application is
 * attached.
 */
class SessionHolder(private val app: Application) : SessionOwner {
    override val viewModelStore = ViewModelStore()

    /** The view model in [viewModelStore], read without building it. */
    private var current: MainViewModel? = null

    /** The mode the live session was built in; null when none is live. The
     *  first caller decides: a later [session] call attaches to it as it is. */
    var mode: SessionMode? = null
        private set

    override fun session(mode: SessionMode): MainViewModel {
        current?.let { return it }
        val factory = object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>): T = MainViewModel(app, mode) as T
        }
        val vm = ViewModelProvider(this, factory)[MainViewModel::class.java]
        current = vm
        this.mode = mode
        // Logcat only: the in-app log lives in the session itself.
        Log.i(TAG, "session started ($mode)")
        return vm
    }

    override fun liveSession(): MainViewModel? = current

    override fun startHeadless(): MainViewModel? {
        current?.let { return it }
        // The activity's gate, read the same way (MainActivity.onCreate).
        if (CrashReporter.pending(app) != null || SafeMode.beginBoot(app)) {
            Log.i(TAG, "headless start held back: a crash report or a stalled boot")
            WakeNotices.couldNotWake(app)
            return null
        }
        val vm = session(SessionMode.Headless)
        // As the activity does: a start that ran this long without crashing
        // clears the boot marker.
        ProcessScope.main.launch {
            delay(BOOT_STABLE_MS)
            if (current === vm) SafeMode.bootStable(app)
        }
        return vm
    }

    override fun startWindow(reason: WindowReason): Boolean {
        current?.let {
            it.startWindow(reason, builtSession = false)
            return true
        }
        val vm = startHeadless() ?: return false
        vm.startWindow(reason, builtSession = true)
        return true
    }

    override fun taskRemoved(): Boolean {
        val vm = current ?: return true
        if (mode == SessionMode.Headless && vm.windowUnattended) {
            Log.i(TAG, "task removed during an unattended headless window: ignored")
            return false
        }
        endSession(SessionEnd.Quit)
        return true
    }

    override fun endSession(reason: SessionEnd) {
        val vm = current ?: return
        Log.i(TAG, "session ended ($reason)")
        if (reason == SessionEnd.HeadlessDone) {
            vm.skipQuitSleepOnClear()
            // A window that finished on its own didn't crash its start, even
            // if it ended inside the 8 s: clear the boot marker, or the next
            // start would read it as a stalled boot.
            SafeMode.bootStable(app)
        }
        current = null
        mode = null
        viewModelStore.clear()
    }

    private companion object {
        const val TAG = "CremaSession"

        /** How long a start runs before its boot counts as stable (the same
         *  8 s as the activity's). */
        const val BOOT_STABLE_MS = 8_000L
    }
}
