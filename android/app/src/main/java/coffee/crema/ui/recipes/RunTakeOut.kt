package coffee.crema.ui.recipes

import coffee.crema.core.HistoryDbException
import coffee.crema.history.ShotRow
import coffee.crema.ui.UndoNotice
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * "Not part of a recipe" (recipes-unified §4.3, #1225): a shot out of its
 * run, with Undo. The core changes the shot and the run together, or neither.
 */
class RunTakeOut(
    private val scope: CoroutineScope,
    private val takeOut: suspend (shotId: String) -> Unit,
    private val putBack: suspend (runId: String, shotId: String) -> Unit,
    private val notify: (String) -> Unit,
    private val log: (String) -> Unit,
) {
    private val _undo = MutableStateFlow<UndoNotice?>(null)
    /** The last one's message, with Undo. */
    val undo: StateFlow<UndoNotice?> = _undo.asStateFlow()

    private val _failed = MutableStateFlow<UndoNotice?>(null)
    /** An edit that failed without a reason to give, with Try again. */
    val failed: StateFlow<UndoNotice?> = _failed.asStateFlow()
    private var retry: (() -> Unit)? = null

    private class Out(val seq: Long, val runId: String, val shotId: String)

    private var last: Out? = null
    private var seq = 0L

    /** Take [row] out of its run; [said] is the core's line for it (`RunDetailPart.takeOut`). */
    fun start(row: ShotRow, said: String) {
        val runId = runIdOf(row.run) ?: return
        edit("Couldn’t take the shot out of its recipe", { takeOut(row.id) }) {
            last = Out(++seq, runId, row.id)
            _undo.value = UndoNotice(said, seq)
        }
    }

    fun undo(seq: Long) {
        val out = last?.takeIf { it.seq == seq } ?: return
        drop(seq)
        edit("Couldn’t put the shot back in its recipe", { putBack(out.runId, out.shotId) })
    }

    /** The message for [seq] went without Undo. */
    fun drop(seq: Long) {
        if (last?.seq == seq) last = null
        _undo.update { it?.takeIf { n -> n.seq != seq } }
    }

    fun tryAgain(seq: Long) {
        val again = retry?.takeIf { _failed.value?.seq == seq } ?: return
        dropFailed(seq)
        again()
    }

    /** The message for [seq] went without Try again. */
    fun dropFailed(seq: Long) {
        if (_failed.value?.seq != seq) return
        _failed.value = null
        retry = null
    }

    private fun edit(failed: String, write: suspend () -> Unit, done: () -> Unit = {}) {
        scope.launch {
            try {
                write()
                done()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                log("$failed: ${e.message}")
                if (e is HistoryDbException.Refused) {
                    notify("$failed: ${e.detail}")
                } else {
                    retry = { edit(failed, write, done) }
                    _failed.value = UndoNotice("$failed.", ++seq)
                }
            }
        }
    }
}
