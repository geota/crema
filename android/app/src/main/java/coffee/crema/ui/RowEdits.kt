package coffee.crema.ui

import coffee.crema.beans.BagWeightSet
import coffee.crema.beans.LibraryStore
import coffee.crema.beans.savedOver
import coffee.crema.beans.setsFor
import coffee.crema.beans.stampedFor
import coffee.crema.core.Bean
import coffee.crema.core.Container
import coffee.crema.core.Grinder
import coffee.crema.core.HistoryBag
import coffee.crema.core.HistoryHeldBags
import coffee.crema.core.HistoryLibraryBags
import coffee.crema.core.Roaster
import coffee.crema.history.BagChanges
import coffee.crema.history.ShotRow
import coffee.crema.history.historyBags
import coffee.crema.history.sets
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/*
 * How the bean library changes, and the shape the history's list edits take
 * (geota/crema#324). Rows edited from a list read earlier undo whatever landed
 * in between: a rating set while a shot assembled, a bag debit during a bean
 * sync. So a change is a delta on the current rows, inside the update.
 *
 * Two rules hold that up. [UiStore] is the only write to `MainUiState`, and a
 * plain update keeps the current rows whatever its copy says, so
 * `updateUi { it.copy(beans = s.beans) }`, the bug in its simplest form, has
 * no effect. And rows come in two types. A [RowView] is what the state hands out,
 * read as a List. A [Rows] is what an edit passes in and takes back, and only an
 * edit holds one, so an edit built from a list the state handed out doesn't
 * compile. Keeping `rows` past the lambda stays possible but deliberate.
 *
 * The shot history's rows aren't in the UI state (#310 A3b): the history
 * store's memory holds them, and its edits ([coffee.crema.history.HistoryStore.update],
 * [coffee.crema.history.HistoryStore.edit]) run one at a time on the rows as
 * they stand. A list edit of them gets a [Rows] all the same ([rowsForEdit]).
 */

/** Rows as the state hands them out: a read. */
sealed interface RowView<T> : List<T>

/** The current rows, inside an edit. */
sealed interface Rows<T> : List<T>

typealias HistoryView = RowView<ShotRow>
typealias HistoryRows = Rows<ShotRow>
typealias BeanView = RowView<Bean>
typealias BeanRows = Rows<Bean>
typealias RoasterView = RowView<Roaster>
typealias RoasterRows = Rows<Roaster>
typealias GrinderView = RowView<Grinder>
typealias GrinderRows = Rows<Grinder>
typealias ContainerView = RowView<Container>
typealias ContainerRows = Rows<Container>

/** [rows], all of them, read as [shown]: a bean view leaves tombstones out. */
private class ViewOf<T>(val rows: List<T>, private val shown: List<T> = rows) : AbstractList<T>(), RowView<T> {
    override val size: Int get() = shown.size
    override fun get(index: Int): T = shown[index]

    // Two views differ when their hidden rows do, or the state would keep the
    // old one and lose a tombstone edit.
    override fun equals(other: Any?): Boolean = if (other is ViewOf<*>) rows == other.rows else super.equals(other)
    override fun hashCode(): Int = super.hashCode()
}

private class EditOf<T>(val rows: List<T>) : AbstractList<T>(), Rows<T> {
    override val size: Int get() = rows.size
    override fun get(index: Int): T = rows[index]
}

/** Rows for a state that isn't the app's: the defaults, tests, fixtures. A write
 *  of one still has no effect outside [UiStore.edit]. */
fun <T> rowViewOf(rows: List<T> = emptyList()): RowView<T> = ViewOf(rows)

/**
 * The bags as the state hands them out: a tombstone (a Visualizer bag deleted
 * here, kept so the next pull doesn't add it back; #488 review S5) is left
 * out. Edits get every row, and [withTombstones] reads them all.
 */
fun beanViewOf(rows: List<Bean>): BeanView = ViewOf(rows, rows.filter { it.deletedAt == null })

/**
 * The roasters as the state hands them out: a tombstone (a Visualizer roaster
 * deleted here, kept so the next pull doesn't add it back and its bags keep
 * their link; #488 review SF1) is left out of every list, picker, lookup and
 * count. Edits get every row, and [withTombstones] reads them all.
 */
fun roasterViewOf(rows: List<Roaster>): RoasterView = ViewOf(rows, rows.filter { it.deletedAt == null })

/**
 * The containers as the state hands them out (#670): a tombstone (deleted
 * here, kept so a restore doesn't bring it back) is left out. Edits get every
 * row, and [withTombstones] reads them all.
 */
fun containerViewOf(rows: List<Container>): ContainerView = ViewOf(rows, rows.filter { it.deletedAt == null })

/** Every row, tombstones included: what the sync, the library file, backups and restores take. */
fun <T> RowView<T>.withTombstones(): List<T> = (this as ViewOf<T>).rows

/** Rows for an edit outside [UiStore], in tests of what an edit does. */
fun <T> rowsForTest(rows: List<T>): Rows<T> = EditOf(rows)

/** [rows], someone else's (the history store's, #310 A3b), as an edit's rows: the shape the list edits take. */
fun <T> rowsForEdit(rows: List<T>): Rows<T> = EditOf(rows)

/** These rows with [transform] applied to each. */
fun <T> Rows<T>.mapped(transform: (T) -> T): Rows<T> = EditOf(map(transform))

/** These rows without those [predicate] refuses. */
fun <T> Rows<T>.filtered(predicate: (T) -> Boolean): Rows<T> = EditOf(filter(predicate))

/** [next], worked out from these rows, as the result of an edit. */
fun <T> Rows<T>.with(next: List<T>): Rows<T> = EditOf(next)

/** The stale shape: a list read from the state before this edit began. */
@Deprecated("Build the result from the edit's rows, not from a list the state handed out.", level = DeprecationLevel.ERROR)
@Suppress("UNUSED_PARAMETER")
fun <T> Rows<T>.with(stale: RowView<T>): Rows<T> = error("unreachable")

/**
 * Everything [UiStore.edit] can change, at once. The shot history isn't here: its rows are the store's (#310 A3b).
 * A bag already in the library changes weight only through [sets] ([savedOver]).
 */
data class LibraryRows(
    val beans: BeanRows,
    val roasters: RoasterRows,
    val grinders: GrinderRows,
    val containers: ContainerRows,
    val sets: List<BagWeightSet> = emptyList(),
)

/** These rows with what a debit or a move left in each bag of [sets], stamped at [atMs]. */
internal fun LibraryRows.setting(sets: List<BagWeightSet>, atMs: Long): LibraryRows =
    if (sets.isEmpty()) this else copy(beans = beans.with(beans.stampedFor(sets, atMs)), sets = this.sets + sets)

/** Change rows in one atomic write: see [UiStore.edit]. */
typealias EditRows = (rows: (LibraryRows) -> LibraryRows, rest: (MainUiState) -> MainUiState) -> Unit

/** The one write to `MainUiState`. */
class UiStore(initial: MainUiState) {
    private val flow = MutableStateFlow(initial)

    val state: StateFlow<MainUiState> = flow.asStateFlow()
    val value: MainUiState get() = flow.value

    // A logical ownership gate: never hold a thread lock across an IO
    // suspension. All ordinary library writes enter this monitor first.
    private val libraryGate = Any()
    private var token: RecipeOwner? = null
    private var blocked = false
    private var blockedOwner: RecipeOwner? = null
    private var stamp = LibraryStore.Snapshot(initial.libraryFile(), null, 0)

    // The bags' weights are `history.db`'s (X70). Guarded by [libraryGate].
    private var loaded = false
    private var storeHoldsBags = false
    private val arrived = LinkedHashMap<String, HistoryBag>()
    private val left = LinkedHashSet<String>()

    /** The bags and the id they were saved with, for the store to agree on: null while they can't be told. */
    internal fun bagsForStore(): HistoryLibraryBags? = synchronized(libraryGate) {
        if (!loaded || !stamp.readable || blocked || token != null) return null
        storeHoldsBags = true
        HistoryLibraryBags(stamp.bagsId, flow.value.beans.historyBags(), emptyList())
    }

    /** Whether the store has been given the bags: from then on a debit is its own. */
    internal val bagsAreTheStores: Boolean get() = synchronized(libraryGate) { storeHoldsBags }

    /** The bags that came or went and the store hasn't heard of, or null for none. */
    internal fun bagChanges(): BagChanges? = synchronized(libraryGate) {
        if (arrived.isEmpty() && left.isEmpty()) null else BagChanges(arrived.values.toList(), left.toList())
    }

    internal fun bagChangesLanded(changes: BagChanges) = synchronized(libraryGate) {
        for (bag in changes.arrived) arrived.remove(bag.beanId, bag)
        left.removeAll(changes.left.toSet())
    }

    private fun noteBags(before: List<Bean>, after: List<Bean>) {
        val was = before.mapTo(HashSet()) { it.id }
        val now = after.mapTo(HashSet()) { it.id }
        for (bag in after.filter { it.id !in was }.historyBags()) {
            arrived[bag.beanId] = bag
            left.remove(bag.beanId)
        }
        for (id in was - now) {
            arrived.remove(id)
            left += id
        }
    }

    /**
     * The store's weights copied, and its id. Whether anything changed, to be
     * saved. While a recipe cut owns the library nothing does: the cut's own
     * copy, or the next one after it, has them.
     */
    internal fun copyWeights(held: HistoryHeldBags, atMs: Long): Boolean = synchronized(libraryGate) {
        if (!loaded || blocked || token != null) return false
        val rows = flow.value.beans.withTombstones()
        val sets = rows.setsFor(held.sets())
        if (sets.isEmpty() && stamp.bagsId == held.id) return false
        if (sets.isNotEmpty()) flow.update { it.copy(beans = beanViewOf(rows.stampedFor(sets, atMs).savedOver(rows, sets))) }
        stamp = stamp.copy(bagsId = held.id)
        true
    }

    internal class RecipeOwner internal constructor(var snapshot: LibraryStore.Snapshot, var flushed: Boolean)

    internal val recipeLibraryBlocked: Boolean get() = synchronized(libraryGate) { blocked || token != null }
    internal val recipeCutInFlight: Boolean get() = synchronized(libraryGate) { token != null }

    internal fun requireLibraryWritable() = synchronized(libraryGate) {
        check(!blocked && token == null) { "Recipe capture is awaiting its durable library acknowledgement" }
    }

    /** Ordinary library snapshots take their stamp at the same instant. */
    internal fun librarySnapshot(): LibraryStore.Snapshot = synchronized(libraryGate) {
        requireLibraryWritable()
        stamp.copy(library = flow.value.libraryFile())
    }

    internal fun installLibrary(snapshot: LibraryStore.Snapshot) = synchronized(libraryGate) {
        check(token == null && blockedOwner == null) { "Recipe capture owns the library" }
        val before = flow.value.beans
        install(snapshot)
        if (loaded) noteBags(before, flow.value.beans)
        loaded = true
        blocked = snapshot.pending
    }

    internal fun resetLibraryStamp(snapshot: LibraryStore.Snapshot) = synchronized(libraryGate) {
        requireLibraryWritable()
        stamp = snapshot
        storeHoldsBags = false
        arrived.clear()
        left.clear()
    }

    internal fun beginRecipeCut(): RecipeOwner = synchronized(libraryGate) {
        check(token == null) { "Another recipe capture owns the library" }
        (blockedOwner ?: RecipeOwner(stamp.copy(library = flow.value.libraryFile()), blocked)).also { token = it }
    }

    /** The cut's library is installed. The fence stays closed while
     * [backlog] remains (#1047 R2): a cut that stops at a held head leaves
     * no ordinary edit in, so the next cut has no UI snapshot to flush. */
    internal fun finishRecipeCut(owner: RecipeOwner, snapshot: LibraryStore.Snapshot, backlog: Boolean = false) = synchronized(libraryGate) {
        check(token === owner) { "Recipe library owner changed" }
        install(snapshot)
        blocked = backlog
        blockedOwner = null
        token = null
    }

    internal fun blockRecipeCut(owner: RecipeOwner) = synchronized(libraryGate) {
        check(token === owner) { "Recipe library owner changed" }
        blocked = true
        blockedOwner = owner
        token = null // only the explicit recovery route may re-enter
    }

    private fun install(snapshot: LibraryStore.Snapshot) {
        val lib = snapshot.library
        flow.update {
            it.copy(beans = beanViewOf(lib.beans), roasters = roasterViewOf(lib.roasters), grinders = rowViewOf(lib.grinders),
                containers = containerViewOf(lib.containers),
                activeBeanId = lib.activeBeanId, activeGrinderId = lib.activeGrinderId)
        }
        stamp = snapshot
    }

    /** Apply [transform] to the current state. Rows stay as they are now.
     * Explicit pointer mutations use [edit]; the check also catches accidental
     * pointer changes through an ordinary pure UI transform. */
    fun update(transform: (MainUiState) -> MainUiState) = synchronized(libraryGate) {
        flow.update { current ->
            val next = transform(current).keepingRowsOf(current)
            if (next.activeBeanId != current.activeBeanId || next.activeGrinderId != current.activeGrinderId) requireLibraryWritable()
            next
        }
    }

    /** Apply rows plus pointer/other state changes at the actual UI boundary.
     * A refused recipe gate never invokes the ordinary row edit lambda. */
    fun edit(rows: (LibraryRows) -> LibraryRows, rest: (MainUiState) -> MainUiState = { it }) = synchronized(libraryGate) {
        requireLibraryWritable()
        val before = flow.value.beans
        flow.update { current ->
            val edited = rows(LibraryRows(current.beans.forEdit(), current.roasters.forEdit(), current.grinders.forEdit(), current.containers.forEdit()))
            rest(current).copy(
                beans = beanViewOf((edited.beans as EditOf<Bean>).rows.savedOver(current.beans.withTombstones(), edited.sets)),
                roasters = roasterViewOf((edited.roasters as EditOf<Roaster>).rows),
                grinders = edited.grinders.forState(),
                containers = containerViewOf((edited.containers as EditOf<Container>).rows),
            )
        }
        if (flow.value.beans !== before) noteBags(before, flow.value.beans)
    }

    private fun MainUiState.keepingRowsOf(current: MainUiState): MainUiState =
        if (beans === current.beans && roasters === current.roasters && grinders === current.grinders && containers === current.containers) this
        else copy(beans = current.beans, roasters = current.roasters, grinders = current.grinders, containers = current.containers)

    private fun <T> RowView<T>.forEdit(): Rows<T> = EditOf((this as ViewOf<T>).rows)

    private fun <T> Rows<T>.forState(): RowView<T> = ViewOf((this as EditOf<T>).rows)
}
