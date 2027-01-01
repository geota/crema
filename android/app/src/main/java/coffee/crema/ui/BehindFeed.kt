package coffee.crema.ui

import coffee.crema.core.BehindPoint
import coffee.crema.core.BehindShot
import coffee.crema.core.BehindShots
import coffee.crema.core.CremaBridge
import coffee.crema.core.GraphBehind
import coffee.crema.core.HistoryChangeSet
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.Json
import java.util.concurrent.atomic.AtomicLong

/** What [BehindFeed] reads from the shot history. */
interface BehindReads {
    /** The live bags, which say which shots are the same coffee, are in the history. */
    suspend fun liveIn(): Boolean

    /** The shots of a `ShotPair` ([coffee.crema.core.HistoryDb.shotsBehind]); null on a history that keeps none. */
    suspend fun shots(pair: String): String?

    /** Shot [id]'s curve ([coffee.crema.core.behindCurve]), or null when it can't be read. */
    suspend fun curve(id: String): String?
}

/**
 * The shots that can be behind the live graph, from the history to the core
 * and back (shot-insight spec, part B); web's `BehindFeed`. The core says which
 * coffee and profile come next, the history finds their two shots, and the
 * core keeps the ones a shot starts with and says which to draw. Nothing waits
 * for any of it: a shot started before an answer has nothing behind it.
 */
class BehindFeed(
    scope: CoroutineScope,
    private val json: Json,
    private val bridge: CremaBridge,
    private val reads: BehindReads,
    /** A shot runs: nothing is read then. */
    private val busy: () -> Boolean,
    private val log: (String) -> Unit,
) {
    private val asks = Channel<Unit>(Channel.CONFLATED)
    /** Counts the asks. */
    private val asked = AtomicLong()
    private val toldFlow = MutableStateFlow(0L)

    /** Moves when the core's answer may have. */
    val told: StateFlow<Long> = toldFlow.asStateFlow()

    /** The next shot's pair, as last asked. */
    @Volatile private var pair: String? = null

    /** The curves read last, by shot: a mark or a note reads none again. */
    private var curves: Map<String, List<BehindPoint>> = emptyMap()

    init {
        scope.launch(Dispatchers.Default) { for (ask in asks) read() }
    }

    /** The coffee, the profile or the recipe may have changed: another pair is looked up. */
    fun check() {
        if (busy()) return
        val next = next()
        if (next == pair) return
        pair = next
        toldFlow.update { it + 1 }
        refresh()
    }

    /**
     * The history changed; null: anything may have. The core lets go of the
     * next shot's ones the change may have made wrong, also while a shot runs,
     * and they are read again.
     */
    fun changed(change: HistoryChangeSet?) {
        if (runCatching { bridge.shotsBehindChanged(change) }.getOrDefault(false)) toldFlow.update { it + 1 }
        refresh()
    }

    /** Reads the pair's shots again. An answer still on its way is dropped. */
    fun refresh() {
        asked.incrementAndGet()
        asks.trySend(Unit)
    }

    /** The shot to draw. [shotShown]: the graph shows a shot, running or done, not the ready state. */
    fun drawn(setting: GraphBehind?, shotShown: Boolean): BehindShot? {
        if (setting == null || setting == GraphBehind.Off) return null
        return runCatching { json.decodeFromString(BehindShot.serializer().nullable, bridge.graphBehind(setting.string, shotShown)) }.getOrNull()
    }

    private fun next(): String? = runCatching { bridge.nextShotPair() }.getOrNull()?.takeIf { it != "null" }

    private suspend fun read() {
        if (busy()) return
        val ask = asked.get()
        val wanted = next().also { pair = it } ?: return
        try {
            if (!reads.liveIn()) return
            val found = json.decodeFromString(BehindShots.serializer(), reads.shots(wanted) ?: return)
            val kept = HashMap<String, List<BehindPoint>>()
            suspend fun whole(shot: BehindShot?): BehindShot? {
                val points = shot?.points?.ifEmpty { kept[shot.id] ?: curves[shot.id] ?: curve(shot.id) } ?: return null
                if (points.isNotEmpty()) kept[shot.id] = points
                return shot.copy(points = points)
            }
            val shots = found.copy(marked = whole(found.marked), last = whole(found.last))
            curves = kept
            // Asked for before the last change, or a shot began: not the next shot's.
            if (ask != asked.get() || busy()) return
            bridge.setShotsBehind(wanted, json.encodeToString(BehindShots.serializer(), shots))
            toldFlow.update { it + 1 }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // The next change asks again.
            log("The shots behind the graph couldn't be read: ${e.message}")
        }
    }

    private suspend fun curve(id: String): List<BehindPoint> =
        reads.curve(id)?.let { json.decodeFromString(ListSerializer(BehindPoint.serializer()), it) }.orEmpty()
}
