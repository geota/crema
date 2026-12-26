package coffee.crema.diag

import android.os.SystemClock
import coffee.crema.core.Command
import coffee.crema.core.CoreOutput
import coffee.crema.core.Event
import coffee.crema.core.MachineState
import coffee.crema.core.WaterFollowView
import coffee.crema.core.WriteTarget
import coffee.crema.ui.shotStopTimedText
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * A nightly's log of the hot water after a shot (#864, planning
 * `specs/shot-water.md`): for each drink every state the DE1 reported, scale
 * reading and command, from the start of its shot until [AFTER_MS] after the
 * water was asked for, or after the shot when none was. Only a nightly makes
 * one. A file per drink, the newest [KEEP]; it holds no names, serials or
 * addresses. A log that can't be written never disturbs a shot.
 */
class WaterTrialLog(
    private val dir: File,
    /** The build, the DE1 and the settings, for the first lines. */
    private val about: () -> String,
    /** What the core shows of the water now. */
    private val follows: () -> WaterFollowView?,
    /** Runs a file write off the core's lane, one after another. */
    private val inBackground: (() -> Unit) -> Unit = { it() },
    private val mono: () -> Long = SystemClock::elapsedRealtime,
    private val wall: () -> Long = System::currentTimeMillis,
) {
    private class Drink(val startedAt: Long, val wallAt: Long) {
        val lines = StringBuilder()
        /** When it ends: set once the shot is over, later once water is asked for. */
        var until: Long = startedAt + LONGEST_MS
        var watered = false
    }

    private val lock = Any()
    /** Held around the files; [erased] drops a write queued before an erase. */
    private val fileLock = Any()
    private var erased = 0
    private var drink: Drink? = null
    private var pouring = false

    /** An output of the core, before it applies: on the core's lane, so nothing is thrown. */
    fun saw(output: CoreOutput) = synchronized(lock) {
        quietly { finishIfOver() }
        output.events.forEach { quietly { event(it) } }
        output.commands.forEach { quietly { command(it) } }
    }

    /** A write reached its device, or didn't. In the write's path: nothing is thrown. */
    fun wrote(what: String, bytes: ByteArray, ok: Boolean) = synchronized(lock) {
        quietly { note("${if (ok) "written" else "NOT WRITTEN"}  $what ${hex(bytes.map { it.toInt() and 0xff })}") }
    }

    /** What the log can't do is left out of it; the drink goes on. */
    private inline fun quietly(log: () -> Unit) {
        runCatching(log).onFailure { e -> runCatching { note("log        failed: ${e.javaClass.simpleName}") } }
    }

    /** Every kept drink, the newest last, with the one still going; null for none. */
    fun export(): String? = synchronized(lock) {
        finishIfOver()
        val going = drink?.let(::file)
        val kept = synchronized(fileLock) { files().filter { it != going }.mapNotNull { runCatching { it.readText() }.getOrNull() } }
        (kept + listOfNotNull(drink?.let { text(it) + "still going\n" })).joinToString("\n").ifEmpty { null }
    }

    fun erase() = synchronized(lock) {
        drink = null
        synchronized(fileLock) {
            erased++
            dir.deleteRecursively()
        }
        Unit
    }

    private fun event(event: Event) {
        when (event) {
            is Event.MachineStateChanged -> {
                val shot = event.content.state == MachineState.Espresso
                if (shot && !pouring) start()
                note("DE1        ${event.content.state.string} / ${event.content.substate.string}")
                if (pouring && !shot) drink?.let { if (!it.watered) it.until = mono() + AFTER_MS }
                pouring = shot
            }
            is Event.ScaleReading -> note(String.format(Locale.ROOT, "scale      %.1f g, %.1f g/s", event.content.weight, event.content.flow))
            is Event.WaterFollowChanged -> {
                val now = follows()
                note("water      ${now?.kind?.string ?: "nothing"}${now?.title?.let { ": $it" } ?: ""}")
                // Kept as it goes, so a step that ends Crema still has its drink.
                drink?.let(::keep)
            }
            is Event.StopTriggered -> note("core       StopTriggered ${event.content.reason.string}")
            is Event.ShotStopTimed -> note("core       ${shotStopTimedText(event.content.ahead_ms)}")
            is Event.CancelledWaterStopped -> note("core       ${event.content.message}")
            is Event.ShotCompleted, is Event.ShotStartEnded, is Event.FlowNotEntered,
            is Event.GroupHeadNotPressed, is Event.ScaleLinkDead, is Event.StopNotHonoured, is Event.WaterSessionStarted,
            is Event.WaterSessionCompleted, is Event.CupEnded, is Event.MachineRequestDropped, is Event.MachineRequestRefused,
            -> note("core       ${event::class.simpleName}")
            else -> {}
        }
    }

    private fun command(command: Command) {
        when (command) {
            is Command.WriteCharacteristic -> {
                val write = command.content
                val water = write.target == WriteTarget.De1RequestedState && write.data.firstOrNull()?.toInt() == HOT_WATER
                note("command    ${write.target.string} ${hex(write.data.map { it.toInt() })}${if (water) "  (hot water)" else ""}")
                if (water) drink?.let {
                    it.watered = true
                    it.until = mono() + AFTER_MS
                    keep(it)
                }
            }
            is Command.WriteScale -> note("command    Scale ${hex(command.content.data.map { it.toInt() })}")
            Command.Stop -> note("command    Stop")
            Command.CancelStop -> note("command    CancelStop")
            Command.ReadState -> note("command    ReadState")
            // Another device's; not part of the drink.
            is Command.WriteGrinder, is Command.WriteDoseScale -> {}
        }
    }

    private fun start() {
        val last = drink
        drink = Drink(mono(), wall())
        last?.let { quietly { keep(it) } }
    }

    private fun note(line: String) {
        val d = drink ?: return
        d.lines.append(String.format(Locale.ROOT, "%8.3f  ", (mono() - d.startedAt) / 1000.0)).append(line).append('\n')
    }

    private fun finishIfOver() {
        val d = drink ?: return
        if (mono() < d.until) return
        drink = null
        keep(d)
    }

    private fun keep(d: Drink) {
        val text = text(d)
        val at = synchronized(fileLock) { erased }
        inBackground {
            synchronized(fileLock) {
                if (at == erased) runCatching {
                    dir.mkdirs()
                    file(d).writeText(text)
                    files().dropLast(KEEP).forEach { it.delete() }
                }
            }
        }
    }

    private fun file(d: Drink) = File(dir, "drink-${d.wallAt}.txt")

    private fun text(d: Drink): String =
        "== Shot at ${STAMP.format(Instant.ofEpochMilli(d.wallAt).atZone(ZoneId.systemDefault()))} ==\n${runCatching(about).getOrDefault("(no details)")}\n${d.lines}"

    /** The kept drinks, oldest first. */
    private fun files(): List<File> = dir.listFiles { f -> f.name.startsWith("drink-") }.orEmpty().sortedBy { it.name }

    private fun hex(bytes: List<Int>) = bytes.joinToString("") { String.format(Locale.ROOT, "%02x", it) }

    companion object {
        /** Its folder in the app's own files. */
        const val DIR = "water-trial"
        const val KEEP = 30
        /** Past the core's `FOLLOW_LATE`, which this log is to measure. */
        private const val AFTER_MS = 90_000L
        /** A shot whose end never came (a lost link). */
        private const val LONGEST_MS = 10 * 60_000L
        /** The DE1's requested-state byte for hot water. */
        private const val HOT_WATER = 6
        private val STAMP = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss", Locale.ROOT)
    }
}

/** Run [write] and log whether it reached its device; one that throws didn't. */
internal inline fun WaterTrialLog?.logged(what: String, bytes: ByteArray, write: () -> Boolean): Boolean {
    var ok = false
    try {
        ok = write()
        return ok
    } finally {
        this?.wrote(what, bytes, ok)
    }
}
