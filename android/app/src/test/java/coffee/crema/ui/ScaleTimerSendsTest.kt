package coffee.crema.ui

import coffee.crema.core.CremaBridge
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.serialization.json.Json
import org.junit.After
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * Devices › Scale's timer toggle and reset (#988): Android sends the core's
 * `start_timer` / `stop_timer` / `reset_timer` writes, the per-scale frames
 * web sends, through the shared command lane to the scale. One test per
 * scale family pins the bytes that reach the scale's write.
 */
class ScaleTimerSendsTest {
    private val dispatcher = StandardTestDispatcher()
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val writes = mutableListOf<List<Int>>()
    private val log = mutableListOf<String>()

    @After fun tearDown() = scope.cancel()

    private fun controller(name: String): ScaleController {
        val bridge = CremaBridge()
        bridge.connectScale(name, emptyList())
        val lane = CoreLane(
            scope = scope,
            currentLinks = { testLinks() },
            json = Json { ignoreUnknownKeys = true },
            log = { log += it },
            writeDe1 = { _, _, _, _, _, _ -> false },
            writeScale = { bytes -> writes += bytes.map { it.toInt() and 0xFF } },
            profileWriteFailed = { "{}" },
            dispatcher = dispatcher,
        )
        var ui = MainUiState()
        return ScaleController(
            lane = lane,
            json = Json { ignoreUnknownKeys = true },
            bridge = bridge,
            scope = scope,
            uiState = { ui },
            updateUi = { ui = it(ui) },
            updateLive = {},
            appendLog = { log += it },
            notify = {},
            refusesOwnEdit = { false },
            refreshStopTargets = {},
            presumeDead = {},
        )
    }

    /** The writes for one verb, in order. */
    private fun sent(c: ScaleController, verb: ScaleController.() -> Unit): List<List<Int>> {
        writes.clear()
        c.verb()
        dispatcher.scheduler.advanceUntilIdle()
        return writes.toList()
    }

    private fun assertSends(name: String, start: List<List<Int>>, stop: List<List<Int>>, reset: List<List<Int>>) {
        val c = controller(name)
        assertEquals(start, sent(c) { startScaleTimer() }, "$name start")
        assertEquals(stop, sent(c) { stopScaleTimer() }, "$name stop")
        assertEquals(reset, sent(c) { resetScaleTimer() }, "$name reset")
        assertEquals(emptyList(), log.filter { "failed" in it }, "$name: no failures logged")
    }

    private fun f(vararg b: Int) = b.toList()

    @Test
    fun `Bookoo - a reset is preceded by a stop`() = assertSends(
        "BOOKOO_SC",
        start = listOf(f(0x03, 0x0A, 0x04, 0x00, 0x00, 0x0D)),
        stop = listOf(f(0x03, 0x0A, 0x05, 0x00, 0x00, 0x0C)),
        reset = listOf(f(0x03, 0x0A, 0x05, 0x00, 0x00, 0x0C), f(0x03, 0x0A, 0x06, 0x00, 0x00, 0x0F)),
    )

    @Test
    fun `Decent Scale - each frame twice for a scale that may drop commands`() {
        val start = f(0x03, 0x0B, 0x03, 0x00, 0x00, 0x00, 0x0B)
        val stop = f(0x03, 0x0B, 0x00, 0x00, 0x00, 0x00, 0x08)
        val reset = f(0x03, 0x0B, 0x02, 0x00, 0x00, 0x00, 0x0A)
        assertSends("Decent Scale", listOf(start, start), listOf(stop, stop), listOf(reset, reset))
    }

    @Test
    fun `Skale`() = assertSends("Skale", listOf(f(0xDD)), listOf(f(0xD1)), listOf(f(0xD0)))

    @Test
    fun `Felicita`() = assertSends("FELICITA", listOf(f('R'.code)), listOf(f('S'.code)), listOf(f('C'.code)))

    @Test
    fun `Atomheart Eclair`() = assertSends(
        "ECLAIR",
        listOf(f(0x53, 0x01, 0x01)),
        listOf(f(0x45, 0x01, 0x01)),
        listOf(f(0x52, 0x01, 0x01)),
    )

    @Test
    fun `Eureka Precisa and Solo Barista`() {
        for (name in listOf("CFS-9002", "LSJ-001")) {
            assertSends(
                name,
                listOf(f(0xAA, 0x02, 0x33, 0x33)),
                listOf(f(0xAA, 0x02, 0x34, 0x34)),
                listOf(f(0xAA, 0x02, 0x35, 0x35)),
            )
        }
    }

    @Test
    fun `Difluid - a stop is followed by the reset frame`() {
        val startOrReset = f(0xDF, 0xDF, 0x03, 0x02, 0x01, 0x00, 0xC4)
        val stop = f(0xDF, 0xDF, 0x03, 0x01, 0x01, 0x00, 0xC3)
        assertSends("Microbalance", listOf(startOrReset), listOf(stop, startOrReset), listOf(startOrReset))
    }

    @Test
    fun `Timemore`() = assertSends(
        "TIMEMORE",
        listOf(f(0xA5, 0x5A, 0x03, 0x02, 0x00, 0x01, 0x01, 0x00, 0x20)),
        listOf(f(0xA5, 0x5A, 0x03, 0x02, 0x00, 0x01, 0x02, 0x00, 0xFF, 0xD0)),
        listOf(f(0xA5, 0x5A, 0x03, 0x02, 0x00, 0x01, 0x03, 0x00, 0xFF, 0x81)),
    )

    @Test
    fun `a scale with no software timer is sent nothing`() =
        assertSends("smartchef", emptyList(), emptyList(), emptyList())
}
