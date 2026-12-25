package coffee.crema.ui

import coffee.crema.beans.BagWeightSet
import coffee.crema.beans.LibraryStore
import coffee.crema.beans.savedOver
import coffee.crema.beans.stampedFor
import coffee.crema.beans.weightSet
import coffee.crema.core.Bean
import coffee.crema.core.Container
import coffee.crema.core.Grinder
import coffee.crema.core.HistoryLibraryBags
import coffee.crema.core.Roaster
import coffee.crema.history.ShotRow
import coffee.crema.history.toHistory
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
 * A bag already in the library changes weight only through [sets] ([savedOver]), which
 * on history.db are made there first ([UiStore.BagHolder.set]).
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

    internal class RecipeOwner internal constructor(var snapshot: LibraryStore.Snapshot, var flushed: Boolean)

    /** On history.db the bags' weights are there, and the rows here a copy (X70). */
    internal interface BagHolder {
        val holds: Boolean

        /** These bags entered the library with these weights, or left it (null). Never waits. */
        fun changed(bags: Map<String, BagWeightSet?>)

        /** An edit sets these bags' weights: made there first, and [weigh]ed here after. */
        fun set(bags: List<BagWeightSet>)
    }

    @Volatile internal var bagHolder: BagHolder? = null
    private val holder: BagHolder? get() = bagHolder?.takeIf { it.holds }
    private var libraryRead = false

    /** The library's id and live bags, for history.db to compare; null until it is read. */
    internal fun storedBags(): HistoryLibraryBags? = synchronized(libraryGate) {
        if (!libraryRead) null
        else HistoryLibraryBags(stamp.bagsId, flow.value.beans.map { it.weightSet().toHistory() }, emptyList())
    }

    /** history.db's weights ([sets]), over the bags here and in what a recipe cut holds; [bagsId]: the
     * library's from now on. [atMs]: the bags whose weight changed are stamped as edited. */
    internal fun weigh(sets: List<BagWeightSet>, bagsId: String? = null, atMs: Long? = null) = synchronized(libraryGate) {
        fun weighed(beans: List<Bean>): List<Bean> {
            val next = beans.savedOver(beans, sets)
            val moved = if (atMs == null) emptyList() else next.zip(beans).filter { (a, b) -> a !== b }.map { (a, _) -> a.weightSet() }
            return if (atMs == null) next else next.stampedFor(moved, atMs)
        }
        fun weighed(s: LibraryStore.Snapshot) = s.copy(library = s.library.copy(beans = weighed(s.library.beans)), bagsId = bagsId ?: s.bagsId)
        flow.update { it.copy(beans = beanViewOf(weighed(it.beans.withTombstones()))) }
        for (owner in setOfNotNull(token, blockedOwner)) owner.snapshot = weighed(owner.snapshot)
        if (bagsId != null) stamp = stamp.copy(bagsId = bagsId)
    }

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
        install(snapshot)
        libraryRead = snapshot.readable
        blocked = snapshot.pending
    }

    internal fun resetLibraryStamp(snapshot: LibraryStore.Snapshot) = synchronized(libraryGate) {
        requireLibraryWritable()
        stamp = snapshot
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
        // The weights here are history.db's, as the last write left them.
        val now = flow.value.beans.withTombstones()
        install(if (holder == null) snapshot else snapshot.copy(library = snapshot.library.copy(beans = snapshot.library.beans.savedOver(now)), bagsId = stamp.bagsId))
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
        val holder = holder
        var changed = emptyMap<String, BagWeightSet?>()
        var sets = emptyList<BagWeightSet>()
        flow.update { current ->
            val edited = rows(LibraryRows(current.beans.forEdit(), current.roasters.forEdit(), current.grinders.forEdit(), current.containers.forEdit()))
            val before = current.beans.withTombstones()
            val live = before.filter { it.deletedAt == null }.mapTo(HashSet()) { it.id }
            // A bag here already is weighed by history.db first; one that enters has its own weight.
            val (known, own) = if (holder == null) emptyList<BagWeightSet>() to edited.sets else edited.sets.partition { it.beanId in live }
            val beans = (edited.beans as EditOf<Bean>).rows.savedOver(before, own)
            if (holder != null) {
                val now = beans.filter { it.deletedAt == null }.associateBy { it.id }
                changed = now.filterKeys { it !in live }.mapValues { it.value.weightSet() } + (live - now.keys).associateWith { null }
                sets = known
            }
            rest(current).copy(
                beans = beanViewOf(beans),
                roasters = roasterViewOf((edited.roasters as EditOf<Roaster>).rows),
                grinders = edited.grinders.forState(),
                containers = containerViewOf((edited.containers as EditOf<Container>).rows),
            )
        }
        if (changed.isNotEmpty()) holder?.changed(changed)
        if (sets.isNotEmpty()) holder?.set(sets)
    }

    private fun MainUiState.keepingRowsOf(current: MainUiState): MainUiState =
        if (beans === current.beans && roasters === current.roasters && grinders === current.grinders && containers === current.containers) this
        else copy(beans = current.beans, roasters = current.roasters, grinders = current.grinders, containers = current.containers)

    private fun <T> RowView<T>.forEdit(): Rows<T> = EditOf((this as ViewOf<T>).rows)

    private fun <T> Rows<T>.forState(): RowView<T> = ViewOf((this as EditOf<T>).rows)
}
