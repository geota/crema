package coffee.crema.ui

import android.app.Application
import coffee.crema.SessionEnd
import coffee.crema.SessionHolder
import coffee.crema.SessionMode
import coffee.crema.SessionOwner

/**
 * An Application that owns the session the way [coffee.crema.CremaApplication]
 * does, without its crash hooks (which replace the test JVM's uncaught
 * exception handler). For tests that run [MainActivity].
 */
class SessionTestApp : Application(), SessionOwner {
    val sessions = SessionHolder(this)

    override val viewModelStore get() = sessions.viewModelStore

    override fun session(mode: SessionMode): MainViewModel = sessions.session(mode)

    override fun liveSession(): MainViewModel? = sessions.liveSession()

    override fun startHeadless(): MainViewModel? = sessions.startHeadless()

    override fun endSession(reason: SessionEnd) = sessions.endSession(reason)

    override fun startWindow(reason: coffee.crema.headless.WindowReason): Boolean = sessions.startWindow(reason)

    override fun taskRemoved(): Boolean = sessions.taskRemoved()
}
