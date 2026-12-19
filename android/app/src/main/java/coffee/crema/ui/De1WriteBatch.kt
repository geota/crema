package coffee.crema.ui

import coffee.crema.core.Command
import coffee.crema.core.WriteTarget
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CompletableDeferred

/**
 * Run [write] for each of [items] strictly one after another — the next starts
 * only when the previous returned (its retry included). The DE1 write lane of
 * one `CoreOutput` (cohort review 02 P2-2). Top-level for JUnit.
 */
internal suspend fun <T> executeInOrder(items: List<T>, write: suspend (T) -> Unit) {
    for (item in items) write(item)
}

/**
 * One write of a DE1 batch: [write]'s failure — including a timeout or a
 * preemption, which `De1BleManager` raises as `De1WriteFailedException` — is
 * [log]ged and reported as `false`, so the batch goes on; a cancellation of
 * the batch itself propagates. The catch structure of
 * `MainViewModel.deliverDe1Write`, top-level for JUnit (cohort review
 * 2026-10-28, Android P2-1).
 */
internal suspend fun deliverOrLog(write: suspend () -> Boolean, log: (Exception) -> Unit): Boolean =
    try {
        write()
    } catch (ce: kotlinx.coroutines.CancellationException) {
        throw ce
    } catch (e: Exception) {
        log(e)
        false
    }

/**
 * Keeps the writes of one DE1 setting in the order the core made them, across
 * outputs (#1143). Each output's writes run on their own coroutine, and a
 * write joins the link's queue only once the one before it is done, so an
 * edit made during the connect sweep used to overtake the sweep's older write
 * of the same setting, which then put the old value back.
 *
 * Only a write of the same setting waits, so a state request or a profile
 * upload doesn't sit behind a whole sweep. (de1app and Crema's web app put
 * every write in one queue, in order.)
 */
internal class SettingWriteOrder {
    /** The newest write of each setting still to finish. */
    private val newest = ConcurrentHashMap<List<Any>, Turn>()

    /** One write's place; [key] is null for a write that isn't a setting. */
    inner class Turn internal constructor(private val key: List<Any>?) {
        private val finished = CompletableDeferred<Unit>()
        private val before: Turn? = key?.let { newest.put(it, this) }

        /** Wait for the older write of this setting: delivered, failed or held. */
        suspend fun await() {
            before?.finished?.await()
        }

        fun finish() {
            finished.complete(Unit)
            key?.let { newest.remove(it, this) }
        }
    }

    /** The places of one output's [writes]. Call in the order the core made the outputs. */
    fun issue(writes: List<Command.WriteCharacteristic>): List<Turn> = writes.map { Turn(settingOf(it)) }

    private fun settingOf(write: Command.WriteCharacteristic): List<Any>? = when (val target = write.content.target) {
        // One characteristic: each packet carries every steam and hot-water setting.
        WriteTarget.De1ShotSettings, WriteTarget.De1ShotSettingsWhenIdle -> listOf(WriteTarget.De1ShotSettings)
        // `[length, address × 3, value…]`: a setting per register.
        WriteTarget.De1MmrWrite -> listOf(target, write.content.data.drop(1).take(3))
        WriteTarget.De1WaterLevels -> listOf(target)
        else -> null
    }
}
