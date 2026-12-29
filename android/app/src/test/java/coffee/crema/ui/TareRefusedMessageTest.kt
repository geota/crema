package coffee.crema.ui

import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.serialization.json.Json
import org.junit.After
import kotlin.test.Test
import kotlin.test.assertEquals

/** A tare the core refuses tells the user why (geota/crema#50, #1120); one it sends is logged. */
class TareRefusedMessageTest {
    private val dispatcher = StandardTestDispatcher()
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val writes = mutableListOf<ByteArray>()
    private val notices = mutableListOf<String>()
    private val log = mutableListOf<String>()

    @After fun tearDown() = scope.cancel()

    /** Taps Tare with the DE1 in [state], [substate]. */
    private fun tareIn(state: Int, substate: Int) {
        val bridge = CremaBridge()
        bridge.connectScale("BOOKOO_SC", emptyList())
        bridge.onNotification(NotificationSource.DE1_STATE, byteArrayOf(state.toByte(), substate.toByte()), 1_000uL)
        val json = Json { ignoreUnknownKeys = true }
        val lane = CoreLane(
            scope = scope,
            currentLinks = { testLinks() },
            json = json,
            log = {},
            writeDe1 = { _, _, _, _, _, _ -> false },
            writeScale = { writes += it },
            profileWriteFailed = { "{}" },
            dispatcher = dispatcher,
        )
        var ui = MainUiState()
        ScaleController(
            lane = lane,
            json = json,
            bridge = bridge,
            scope = scope,
            uiState = { ui },
            updateUi = { ui = it(ui) },
            updateLive = {},
            appendLog = { log += it },
            notify = { notices += it },
            refusesOwnEdit = { false },
            refreshStopTargets = {},
            presumeDead = {},
        ).applyTareScale()
        dispatcher.scheduler.advanceUntilIdle()
    }

    @Test
    fun `while hot water pours it names the water, not a shot`() {
        tareIn(6, 5)
        assertEquals(
            listOf("Tare ignored — hot water is pouring. Taring now would lose the weight poured so far."),
            notices,
        )
        assertEquals(0, writes.size)
    }

    @Test
    fun `mid-shot it names the shot`() {
        tareIn(4, 5)
        assertEquals(
            listOf("Tare ignored — a shot is running. Taring now would break stop-at-weight."),
            notices,
        )
        assertEquals(0, writes.size)
    }

    @Test
    fun `idle it tares, and only the log says so`() {
        tareIn(2, 0)
        assertEquals(emptyList(), notices)
        assertEquals(1, writes.size)
        assertEquals(listOf("Tare sent: by hand (no scale reading, Bookoo)"), log)
    }
}
