package coffee.crema.ui

import coffee.crema.ble.De1WriteFailedException
import coffee.crema.ble.LinkEndedException
import coffee.crema.ble.TestLink
import coffee.crema.ble.UrgentWriteGate
import coffee.crema.core.Command
import coffee.crema.core.CommandWriteCharacteristicInner
import coffee.crema.core.CommandWriteScaleInner
import coffee.crema.core.CoreOutput
import coffee.crema.core.WriteTarget
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Test
import kotlin.test.assertEquals

/** What the person hears of a command that didn't surely reach its device. */
@OptIn(ExperimentalCoroutinesApi::class)
class LostCommandTest {
    private var link = TestLink()
    private val told = mutableListOf<Pair<String, Boolean>>()
    private var writeDe1: suspend (List<Byte>) -> Boolean = { true }
    private var writeScale: suspend (List<Byte>) -> Unit = {}

    private var admits = true

    private fun TestScope.lane() = CoreLane(
        scope = this,
        json = coreJson,
        log = {},
        writeDe1 = { _, bytes, _, _, guard, _ -> guard?.invoke() != false && writeDe1(bytes.toList()) },
        writeScale = { writeScale(it.toList()) },
        profileWriteFailed = { """{"events":[],"commands":[]}""" },
        currentLinks = { testLinks(de1 = link, scale = link) },
        acceptRequest = { admits },
        tellLost = { text, toRemotes -> told += text to toRemotes },
        dispatcher = StandardTestDispatcher(testScheduler),
    )

    /** Applied at once: on the links there are. */
    private fun CoreLane.applyOutput(output: CoreOutput, asked: Asked? = null) = applyOutput(output, currentLinks(), asked = asked)

    private fun state(byte: Int) = CoreOutput(
        emptyList(),
        listOf(
            Command.WriteCharacteristic(CommandWriteCharacteristicInner(WriteTarget.De1ShotSettings, listOf(1u))),
            Command.WriteCharacteristic(CommandWriteCharacteristicInner(WriteTarget.De1RequestedState, listOf(byte.toUByte()))),
        ),
    )

    private fun scale(vararg bytes: Int) =
        CoreOutput(emptyList(), bytes.map { Command.WriteScale(CommandWriteScaleInner(listOf(it.toUByte()))) })

    private val stop = CoreOutput(emptyList(), listOf(Command.Stop))
    private val tare = Asked("the tare")

    private fun ended(mayHaveArrived: Boolean = false): Nothing {
        link.end()
        throw LinkEndedException("gone", mayHaveArrived)
    }

    @Test
    fun `a command of several writes is told of once, by what surely went out`() = runTest {
        val lane = lane()
        writeScale = { ended() }
        lane.applyOutput(scale(1, 2, 3), asked = tare)
        advanceUntilIdle()
        assertEquals(listOf("The scale lost its connection, so the tare wasn\u2019t sent." to true), told)

        told.clear()
        link = TestLink()
        writeScale = { if (it != listOf<Byte>(1)) ended() }
        lane.applyOutput(scale(1, 2, 3), asked = tare)
        advanceUntilIdle()
        assertEquals(listOf("The scale lost its connection. The tare may not have arrived." to true), told)
    }

    @Test
    fun `a failed setting of the scale is told of here, not on the remotes`() = runTest {
        writeScale = { error("rejected") }
        lane().applyOutput(scale(1), asked = Asked("the scale\u2019s volume", onlyHere = true))
        advanceUntilIdle()
        assertEquals(listOf("The scale didn\u2019t confirm the scale\u2019s volume. It may not have arrived." to false), told)
    }

    @Test
    fun `a tare dropped for a stop is told of`() = runTest {
        writeScale = { throw UrgentWriteGate.WritePreempted("a stop") }
        lane().applyOutput(scale(1), asked = tare)
        advanceUntilIdle()
        assertEquals(1, told.size, "$told")
    }

    @Test
    fun `nothing is said of what went out, of a heartbeat, or of a start's own settings`() = runTest {
        val lane = lane()
        lane.applyOutput(scale(1), asked = tare)
        lane.applyOutput(state(5), asked = Asked("Steam"))
        advanceUntilIdle()
        writeDe1 = { if (it == listOf<Byte>(5)) true else error("rejected") }
        lane.applyOutput(state(5), asked = Asked("Steam"))
        writeScale = { ended() }
        lane.applyOutput(scale(9))
        advanceUntilIdle()
        assertEquals(emptyList(), told)
    }

    @Test
    fun `a start is told of, named by who asked or by itself`() = runTest {
        val lane = lane()
        writeDe1 = { ended(mayHaveArrived = true) }
        lane.applyOutput(state(14), asked = Asked("the skip"))
        lane.applyOutput(state(4)) // the core's, after a profile upload
        lane.applyOutput(state(0)) // an idle machine's own sleep
        advanceUntilIdle()
        assertEquals(
            listOf("The DE1 lost its connection. The skip may not have arrived.", "The DE1 lost its connection. The shot may not have arrived."),
            told.map { it.first },
        )
    }

    /** The water after a shot (#864): nobody taps for it. */
    @Test
    fun `water that starts by itself is told of when its link is lost, not when the core holds it back`() = runTest {
        val lane = lane()
        val water = CoreOutput(
            emptyList(),
            listOf(Command.WriteCharacteristic(CommandWriteCharacteristicInner(WriteTarget.De1RequestedState, listOf(6u), token = "water-1"))),
        )
        admits = false
        lane.applyOutput(water)
        advanceUntilIdle()
        assertEquals(emptyList(), told)
        admits = true
        writeDe1 = { ended() }
        lane.applyOutput(water)
        advanceUntilIdle()
        assertEquals(listOf("The DE1 lost its connection, so Hot water wasn\u2019t sent."), told.map { it.first })
    }

    /** The BLE layer answers false when the DE1 is gone altogether. */
    @Test
    fun `a write skipped for want of a DE1 wasn't sent, one held on a live link is no loss`() = runTest {
        val lane = lane()
        writeDe1 = { false }
        lane.applyOutput(state(5), asked = Asked("Steam"))
        advanceUntilIdle()
        assertEquals(emptyList(), told)
        link.end()
        lane.applyOutput(state(5), asked = Asked("Steam"))
        advanceUntilIdle()
        assertEquals(listOf("The DE1 lost its connection, so Steam wasn\u2019t sent."), told.map { it.first })
    }

    @Test
    fun `a start that a Stop replaced isn't told of`() = runTest {
        val lane = lane()
        val stopped = CompletableDeferred<Unit>()
        // Steam is at the DE1 when the stop pushes it aside.
        writeDe1 = {
            if (it == listOf<Byte>(5)) {
                stopped.await()
                throw De1WriteFailedException("dropped", UrgentWriteGate.WritePreempted("a stop"))
            }
            true
        }
        lane.applyOutput(state(5), asked = Asked("Steam"))
        runCurrent()
        lane.applyOutput(stop)
        stopped.complete(Unit)
        advanceUntilIdle()
        assertEquals(emptyList(), told)
    }

    /** A stop's own write and its cancel may both find the link gone. */
    @Test
    fun `a result is told once`() {
        val lost = LostCommand(LostCommand.STOP, "DE1") { text, remotes -> told += text to remotes }
        link.end()
        lost.failed(link)
        lost.settle()
        lost.failed(link, IllegalStateException())
        lost.settle()
        assertEquals(1, told.size, "$told")
    }

    /** The core cancels a stop with the link it was on, and that says nothing
     *  of the machine: it may run on. */
    @Test
    fun `a stop lost with its link points to the machine, once`() = runTest {
        val lane = lane()
        val byHand = "If it is still running, stop it on the machine."
        writeDe1 = { ended() }
        lane.applyOutput(stop)
        advanceUntilIdle()
        assertEquals(listOf("The DE1 lost its connection, so Stop wasn\u2019t sent. $byHand"), told.map { it.first })

        told.clear()
        link = TestLink()
        writeDe1 = { CompletableDeferred<Boolean>().await() }
        lane.applyOutput(stop)
        runCurrent()
        link.end()
        lane.applyOutput(CoreOutput(emptyList(), listOf(Command.CancelStop)))
        advanceUntilIdle()
        assertEquals(listOf("The DE1 lost its connection. Stop may not have arrived. $byHand"), told.map { it.first })
    }

    @Test
    fun `a stop on a live link is the core's to repeat or cancel`() = runTest {
        val lane = lane()
        writeDe1 = { error("rejected") }
        lane.applyOutput(stop)
        advanceUntilIdle()
        writeDe1 = { CompletableDeferred<Boolean>().await() }
        lane.applyOutput(stop)
        runCurrent()
        lane.applyOutput(CoreOutput(emptyList(), listOf(Command.CancelStop)))
        advanceUntilIdle()
        assertEquals(emptyList(), told)
    }
}
