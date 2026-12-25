package coffee.crema.saver

import coffee.crema.net.HttpClients
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.MockRequestHandleScope
import io.ktor.client.engine.mock.respond
import io.ktor.client.request.HttpRequestData
import io.ktor.client.request.HttpResponseData
import io.ktor.http.HttpStatusCode
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.job
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import org.junit.After
import org.robolectric.RuntimeEnvironment
import java.util.concurrent.CopyOnWriteArrayList

/** A fake web and a virtual clock for the saver's fetches: no test reaches a real server. */
@OptIn(ExperimentalCoroutinesApi::class)
abstract class SaverFetchHarness {
    protected val app get() = RuntimeEnvironment.getApplication()

    protected val requests = CopyOnWriteArrayList<HttpRequestData>()
    @Volatile protected var reply: MockRequestHandleScope.(HttpRequestData) -> HttpResponseData = { ok("") }
    protected fun MockRequestHandleScope.ok(text: String) = respond(text, HttpStatusCode.OK)
    internal val http = SaverHttp {
        HttpClients.create(1_000, 1_000, retryBaseDelayMs = 1, engine = MockEngine { request ->
            requests += request
            reply(request)
        })
    }

    protected val time = TestCoroutineScheduler()
    protected val scope = CoroutineScope(SupervisorJob() + StandardTestDispatcher(time))
    protected val uiScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    protected fun now() = 1_800_000_000_000L + time.currentTime
    protected fun minutes(n: Int) = n * 60_000L

    @After fun end() {
        uiScope.cancel()
        scope.cancel()
        // Let the cancelled work finish here: it may hold the savers' shared lock.
        until("cancelled work") { scope.coroutineContext.job.isCompleted }
    }

    protected fun until(what: String, done: () -> Boolean) {
        val limit = System.nanoTime() + 10_000_000_000
        while (true) {
            time.runCurrent()
            if (done()) return
            check(System.nanoTime() < limit) { "timed out: $what" }
            Thread.sleep(2) // sleep-ok: a poll of real I/O behind virtual time
        }
    }

    /** Long enough for a request that shouldn't be there to arrive. */
    protected fun settle() = repeat(30) { time.runCurrent(); Thread.sleep(5) } // sleep-ok: gives an unwanted request time to arrive

    internal fun controller(make: () -> SaverController) = make().also { c ->
        until("loaded") { c.state.value.ready && !c.state.value.busy }
    }

    internal fun SaverController.edit(change: SaverController.() -> Unit) {
        change()
        until("saved") { !state.value.busy }
    }
}
