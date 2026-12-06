package coffee.crema.ui

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * Swap roles' reconnect (#665, lead review of #882): both scales connect only
 * after both releases, and a Disconnect during the wait cancels it, so a scale
 * the user just disconnected isn't connected again.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class SwapReconnectTest {

    @Test
    fun `connects after the releases`() {
        val scope = TestScope(StandardTestDispatcher())
        val released = CompletableDeferred<Unit>()
        var connects = 0
        val swap = SwapReconnect(scope)
        swap.start(release = { released.await() }, connect = { connects++ })
        scope.advanceUntilIdle()
        assertEquals(0, connects, "not before the release")
        released.complete(Unit)
        scope.advanceUntilIdle()
        assertEquals(1, connects)
    }

    @Test
    fun `a disconnect during the wait cancels the reconnect`() {
        val scope = TestScope(StandardTestDispatcher())
        val released = CompletableDeferred<Unit>()
        var connects = 0
        val swap = SwapReconnect(scope)
        swap.start(release = { released.await() }, connect = { connects++ })
        scope.advanceUntilIdle()
        swap.cancel()
        released.complete(Unit)
        scope.advanceUntilIdle()
        assertEquals(0, connects, "the disconnected scale stays disconnected")
    }

    @Test
    fun `a second swap replaces the first`() {
        val scope = TestScope(StandardTestDispatcher())
        val first = CompletableDeferred<Unit>()
        val log = mutableListOf<String>()
        val swap = SwapReconnect(scope)
        swap.start(release = { first.await() }, connect = { log += "first" })
        scope.advanceUntilIdle()
        swap.start(release = {}, connect = { log += "second" })
        first.complete(Unit)
        scope.advanceUntilIdle()
        assertEquals(listOf("second"), log)
    }
}
