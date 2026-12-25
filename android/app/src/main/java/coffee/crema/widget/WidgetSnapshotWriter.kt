package coffee.crema.widget

import android.content.Context
import coffee.crema.core.WidgetSnapshot
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.launch

/**
 * Hands the session's state to the [WidgetStore] (#824) while a widget is
 * placed: on every change of the state on screen, and on a tick for the
 * readouts and the clock, which that state leaves out. The core drops what
 * isn't worth storing ([coffee.crema.core.widgetRecordJson]).
 */
class WidgetSnapshotWriter(
    private val context: Context,
    private val scope: CoroutineScope,
    /** Emits when the state on screen changes. */
    private val changes: Flow<*>,
    /** The state is loaded: before that a snapshot would say what isn't so. */
    private val ready: () -> Boolean,
    /** History has its rows, so no last shot means there is none. */
    private val shotsReady: () -> Boolean,
    private val snapshot: () -> WidgetSnapshot,
) {
    @OptIn(ExperimentalCoroutinesApi::class)
    fun start() {
        WidgetStore.checkPlaced(context)
        scope.launch {
            WidgetStore.placed.collectLatest { placed ->
                if (!placed) return@collectLatest
                val running = MutableStateFlow(false)
                val tick = running.flatMapLatest { every(if (it) RUNNING_TICK_MS else TICK_MS) }
                merge(changes, tick).conflate().collect {
                    if (!ready()) return@collect
                    // Read here, on the session's own thread.
                    val now = snapshot()
                    val knowsShots = shotsReady()
                    running.value = now.run != null
                    WidgetStore.record(context) { last ->
                        if (now.lastShot == null && !knowsShots) now.copy(lastShot = last?.lastShot) else now
                    }
                }
            }
        }
    }

    private fun every(ms: Long): Flow<Unit> = flow {
        while (true) {
            emit(Unit)
            delay(ms)
        }
    }

    private companion object {
        const val TICK_MS = 10_000L
        const val RUNNING_TICK_MS = 1_000L
    }
}
