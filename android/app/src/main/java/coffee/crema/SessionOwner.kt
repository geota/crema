package coffee.crema

import android.app.Application
import android.util.Log
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.ViewModelStoreOwner
import coffee.crema.ui.MainViewModel

/** How a session was started. Only [Activity] exists in practice today; a
 *  later change makes the [MainViewModel] read it (session-holder deep dive
 *  §7.2). */
enum class SessionMode { Activity, Headless }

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

    /** End the live session, if there is one: its view model is cleared and
     *  the next [session] builds a new one. */
    fun endSession(reason: SessionEnd)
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
        val vm = ViewModelProvider(this, ViewModelProvider.AndroidViewModelFactory(app))[MainViewModel::class.java]
        current = vm
        this.mode = mode
        // Logcat only: the in-app log lives in the session itself.
        Log.i(TAG, "session started ($mode)")
        return vm
    }

    override fun endSession(reason: SessionEnd) {
        val vm = current ?: return
        Log.i(TAG, "session ended ($reason)")
        if (reason == SessionEnd.HeadlessDone) vm.skipQuitSleepOnClear()
        current = null
        mode = null
        viewModelStore.clear()
    }

    private companion object {
        const val TAG = "CremaSession"
    }
}
