package coffee.crema.history

import coffee.crema.beans.BagWeightSet
import coffee.crema.core.HistoryBag
import coffee.crema.core.HistoryBagMoves
import coffee.crema.core.HistoryHeldBags
import coffee.crema.core.HistoryLibraryBags
import kotlinx.serialization.Serializable

/*
 * X70: `history.db` holds each bag's weight, and a shot's row and what it
 * takes from its bag land in one transaction there. The bean library's weight
 * is a copy, and the library carries the id of the file it was copied from.
 */

/** The bean library, as the history store needs it: asked and told under the store's lock, so it never waits. */
internal interface BagLibrary {
    /** Its bags and the id it was last saved with; null while they can't be told (not loaded, unreadable, or a recipe cut owns it). */
    fun bags(): HistoryLibraryBags?

    /** The bags that came in or went since [changesLanded] last heard of them, or null for none. */
    fun changes(): BagChanges?

    /** The store has [changes] now. */
    fun changesLanded(changes: BagChanges)

    /** What the store holds now, to copy; [emptied]: the bags a shot has just emptied. */
    fun copy(held: HistoryHeldBags, emptied: List<String>)
}

/** Bags new to the library, each with its own weight, and those deleted from it. */
internal data class BagChanges(val arrived: List<HistoryBag>, val left: List<String>)

/** A weight someone set: a null part stays as the store has it. */
internal data class BagWeightEdit(val beanId: String, val remaining: Float? = null, val bagSize: Float? = null)

/** What became of a weight someone set ([HistoryStore.setBags]). */
internal enum class BagsSet {
    DONE,

    /** A shot still waits to be written: it would come off a weight measured after it. */
    SAVING,

    /** History can't be written now. */
    UNAVAILABLE,
}

/** A shot with no row that used coffee, waiting in the journal: an aborted pull. */
@Serializable
internal data class JournalDebit(val shotId: String, val beanId: String? = null, val doseG: Float? = null)

/** One open `history.db`'s bags: nothing takes from one until [reconcile] has run at this open. */
internal class HistoryBags(private val db: HistoryDbBridge) {
    /** The weights as last heard, once this open's [reconcile] has run. */
    @Volatile var held: HistoryHeldBags? = null
        private set

    val ready: Boolean get() = held != null

    /** Whether the store writes each row's `bagDebit`: from the first [reconcile] of this file on, at any open. */
    val owned: Boolean get() = ready || everOwned

    private val everOwned: Boolean by lazy { db.now { it.bags() } != null }

    /** The library was last saved with this id, as far as this process knows. */
    @Volatile private var confirmed: String? = null

    fun reconcile(library: HistoryLibraryBags): HistoryHeldBags = db.now { it.reconcileBags(library) }.also {
        held = it
        if (library.id == it.id) confirmed = it.id
    }

    /** What a write did to the weights. */
    fun took(moves: HistoryBagMoves) {
        val now = held ?: return
        if (moves.bags.isEmpty()) return
        val changed = moves.bags.associateBy { it.beanId }
        held = now.copy(bags = now.bags.map { changed[it.beanId] ?: it })
    }

    /** The weights read again, after an answer that didn't come. */
    fun readAgain() {
        if (ready) runCatching { db.now { it.bags() } }.getOrNull()?.let { held = it }
    }

    /** These weights set; the rest of a [BagWeightEdit] stays as held. */
    fun set(edits: List<BagWeightEdit>) {
        val by = held?.bags.orEmpty().associateBy { it.beanId }
        change(edits.map { e ->
            val was = by[e.beanId]
            HistoryBag(e.beanId, e.remaining ?: was?.remaining ?: 0f, e.bagSize ?: was?.bagSize ?: 0f)
        }, emptyList())
    }

    fun change(bags: List<HistoryBag>, forget: List<String>) {
        if (bags.isEmpty() && forget.isEmpty()) return
        try {
            db.now { it.setBags(bags, forget, false) }
        } finally {
            readAgain()
        }
    }

    /** The library has been saved with [id]. */
    fun confirm(id: String) {
        if (confirmed == id || held?.id != id) return
        db.now { it.confirmBags(id) }
        confirmed = id
    }

    /** Whether the store should still hear that the library was saved with [id]. */
    fun unconfirmed(id: String): Boolean = held?.id == id && confirmed != id
}

/** The weights as sets of the library's copy. */
internal fun HistoryHeldBags.sets(): List<BagWeightSet> = bags.map { BagWeightSet(it.beanId, it.remaining, it.bagSize) }
