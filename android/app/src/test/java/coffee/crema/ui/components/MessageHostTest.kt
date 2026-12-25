package coffee.crema.ui.components

import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

/**
 * The temporary messages keep their meaning (brew messages PRD §2): the host
 * dismisses on timeout and on the ✕ through the same [androidx.compose.material3.SnackbarData.dismiss],
 * and the action through `performAction`.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class MessageHostTest {

    @Test
    fun `Undo on the aborted-shot message restores the shot`() = runTest {
        val host = SnackbarHostState()
        val calls = mutableListOf<String>()
        launch { host.showDiscardMessage("Shot discarded", onUndo = { calls += "undo" }, onDrop = { calls += "drop" }) }
        runCurrent()
        val data = assertNotNull(host.currentSnackbarData)
        assertEquals("Undo", data.visuals.actionLabel)
        assertEquals(SnackbarDuration.Long, data.visuals.duration)
        data.performAction()
        runCurrent()
        assertEquals(listOf("undo"), calls)
    }

    @Test
    fun `a timeout or the close button on the aborted-shot message drops the shot`() = runTest {
        val host = SnackbarHostState()
        val calls = mutableListOf<String>()
        launch { host.showDiscardMessage("Shot discarded", onUndo = { calls += "undo" }, onDrop = { calls += "drop" }) }
        runCurrent()
        // What both the host's timeout and the ✕ call.
        assertNotNull(host.currentSnackbarData).dismiss()
        runCurrent()
        assertEquals(listOf("drop"), calls)
        assertNull(host.currentSnackbarData)
    }

    @Test
    fun `the kept-aside notice is pinned until Share or close`() = runTest {
        val host = SnackbarHostState()
        val calls = mutableListOf<String>()
        launch { host.showKeptAsideMessage("Kept aside", onShare = { calls += "share" }, onDismiss = { calls += "dismiss" }) }
        runCurrent()
        val data = assertNotNull(host.currentSnackbarData)
        assertEquals(SnackbarDuration.Indefinite, data.visuals.duration)
        assertNull(messageTimeoutMs(data.visuals, null), "pinned: no timeout, no countdown line")
        data.performAction()
        runCurrent()
        launch { host.showKeptAsideMessage("Kept aside", onShare = { calls += "share" }, onDismiss = { calls += "dismiss" }) }
        runCurrent()
        assertNotNull(host.currentSnackbarData).dismiss()
        runCurrent()
        assertEquals(listOf("share", "dismiss"), calls)
    }

    @Test
    fun `the countdown runs as long as Material's timeout`() {
        assertEquals(4_000L, messageTimeoutMs(CremaMessageVisuals("Saved"), null))
        assertEquals(10_000L, messageTimeoutMs(CremaMessageVisuals("x", "Undo", duration = SnackbarDuration.Long), null))
        // A plain showSnackbar(message) message is Short, as before.
        assertEquals(SnackbarDuration.Short, CremaMessageVisuals("Saved").duration)
    }

    /** PLAN follow-up 3: a newer Save's notice, or its notice going, takes the
     *  older Undo message down instead of queueing behind it. */
    @Test
    fun `a newer Save's notice dismisses the older Undo message`() = runTest {
        val host = SnackbarHostState()
        val calls = mutableListOf<String>()
        val slot = UndoMessageSlot(this, host)
        val undo = { seq: Long -> calls += "undo $seq"; Unit }
        val drop = { seq: Long -> calls += "drop $seq"; Unit }
        slot.follow(coffee.crema.ui.UndoNotice("“Mine” updated", 1), undo, drop)
        runCurrent()
        assertEquals("“Mine” updated", host.currentSnackbarData?.visuals?.message)
        slot.follow(coffee.crema.ui.UndoNotice("“Mine” updated · grind 3 saved", 2), undo, drop)
        runCurrent()
        assertEquals("“Mine” updated · grind 3 saved", host.currentSnackbarData?.visuals?.message, "the newer one shows now")
        // The same notice again (a recomposition) doesn't show it twice.
        slot.follow(coffee.crema.ui.UndoNotice("“Mine” updated · grind 3 saved", 2), undo, drop)
        runCurrent()
        // A Save without an Undo clears the notice: the message goes.
        slot.follow(null, undo, drop)
        runCurrent()
        assertNull(host.currentSnackbarData, "no stale Undo on screen")
        assertEquals(emptyList(), calls, "neither older Undo ran")
        // A notice shown to its end still reports its own seq.
        slot.follow(coffee.crema.ui.UndoNotice("“Mine” updated", 3), undo, drop)
        runCurrent()
        assertNotNull(host.currentSnackbarData).performAction()
        runCurrent()
        assertEquals(listOf("undo 3"), calls)
    }

    /** #861: a recipe pick's grinder message, one at a time, once each. */
    @Test
    fun `a recipe's grinder message shows once, the newest, with Undo when offered`() = runTest {
        val host = SnackbarHostState()
        val calls = mutableListOf<String>()
        val slot = RecipeGrinderMessage(this, host)
        val note = { seq: Long, message: String, undo: Boolean ->
            coffee.crema.ui.RecipeGrinderNote(seq, message, failed = false, canUndo = undo, onItsWay = false)
        }
        val follow = { n: coffee.crema.ui.RecipeGrinderNote? -> slot.follow(n, onUndo = { calls += "undo" }, onDone = { calls += "done $it" }) }
        follow(note(1, "Motto 80 is busy. It's set to 1200 rpm when it's idle.", false))
        runCurrent()
        assertEquals(null, host.currentSnackbarData?.visuals?.actionLabel)
        // On its way: the waiting message stays until the outcome.
        follow(note(2, "Setting Motto 80 to 1200 rpm", false).copy(onItsWay = true))
        runCurrent()
        assertEquals("Motto 80 is busy. It's set to 1200 rpm when it's idle.", host.currentSnackbarData?.visuals?.message)
        follow(note(3, "Motto 80 set to 1200 rpm", true))
        runCurrent()
        assertEquals("Motto 80 set to 1200 rpm", host.currentSnackbarData?.visuals?.message, "the newer one shows now")
        assertEquals("Undo", host.currentSnackbarData?.visuals?.actionLabel)
        // The same message again (a recomposition) leaves it as it is.
        val shown = host.currentSnackbarData
        follow(note(3, "Motto 80 set to 1200 rpm", true))
        runCurrent()
        kotlin.test.assertSame(shown, host.currentSnackbarData)
        assertNotNull(host.currentSnackbarData).performAction()
        runCurrent()
        assertEquals(listOf("done 3", "undo"), calls)
        // Brew left the recipe: the message goes, and nothing runs.
        follow(note(4, "Grinder settings not sent: they're for BOOKOO Motto 80", false))
        runCurrent()
        follow(null)
        runCurrent()
        assertNull(host.currentSnackbarData)
        assertEquals(listOf("done 3", "undo"), calls)
    }
}
