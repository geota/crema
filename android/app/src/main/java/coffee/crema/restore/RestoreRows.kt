package coffee.crema.restore

import coffee.crema.core.ShotPlan
import coffee.crema.core.StorePlan
import coffee.crema.history.ShotRow
import coffee.crema.history.StoredShot
import coffee.crema.history.withHeavy

/** `local − remove + overwrite + add`, from the backup's rows. First of a repeated id wins. */
fun <T> nextRows(local: List<T>, backup: List<T>, plan: StorePlan, id: (T) -> String): List<T> {
    val theirs = LinkedHashMap<String, T>()
    for (r in backup) theirs.putIfAbsent(id(r), r)
    val remove = plan.remove.toHashSet()
    val overwrite = plan.overwrite.toHashSet()
    val kept = local.filterNot { id(it) in remove }.map { r -> if (id(r) in overwrite) theirs[id(r)] ?: r else r }
    val here = local.mapTo(HashSet(), id)
    val added = plan.add.filterNot { it in here }.mapNotNull { theirs[it] }
    return added + kept
}

/** The history a plan leaves, and the shots whose heavy parts to write: [series] whole, [next] as rows (#310 P4a). */
class NextShots(val next: List<ShotRow>, val series: List<StoredShot>)

/**
 * The history a plan leaves over [local]. Merge keeps local rows and fills a
 * lost curve; a shot on a bean already here pays nothing from this bag; a shot
 * deleted here that the plan revives comes back as the backup's row. A row
 * this device made meanwhile with a backup row's id is kept, once. [rowOf]
 * makes the row of a shot the plan writes whole: the backup's, or a local row
 * with the backup's curve.
 */
fun nextShots(
    local: List<ShotRow>,
    backup: List<StoredShot>,
    plan: ShotPlan,
    replace: Boolean = false,
    /** Rows the restore's run merge removed here: one the backup holds is added instead, in either mode (#1262). */
    gone: Collection<String> = emptyList(),
    /** Whether a local row has its curve: a row holds none in memory, so the store says (#310 P4a). */
    hasCurve: (ShotRow) -> Boolean,
    rowOf: (StoredShot) -> ShotRow,
): NextShots {
    val theirs = LinkedHashMap<String, StoredShot>()
    for (s in backup) theirs.putIfAbsent(s.id, s)
    val remove = plan.remove.toHashSet()
    val here = local.mapTo(HashSet()) { it.id }
    // A row the plan adds that has turned up here since (a pull's stub landing
    // during step 7) gets what the plan would have given it, had it been here:
    // Replace overwrites it; Merge keeps it, and fills its curve.
    val arrived = plan.add.filter { it in here }
    val replaced = (plan.overwrite + plan.revive + if (replace) arrived else emptyList()).toHashSet()
    val fill = (plan.fill + if (replace) emptyList() else arrived).toHashSet()
    val zero = plan.zeroDebit.toHashSet()
    val series = mutableListOf<StoredShot>()
    val kept = local.filterNot { it.id in remove }.map { s ->
        val b = theirs[s.id] ?: return@map s
        when {
            // The backup's row. With no curve of its own it keeps the one here, the
            // same shot's curve: a shot written without samples keeps the stored
            // curve, so memory matches what a reload shows.
            s.id in replaced -> rowOf(b.also { series += it })
            s.id in fill && !hasCurve(s) && b.samples.isNotEmpty() ->
                // The backfill rule: the curve only, never over a curve here.
                s.withHeavy(b.samples, null, null)
                    .copy(durationMs = if (s.durationMs > 0) s.durationMs else b.durationMs)
                    .also { series += it }
                    .let(rowOf)
            else -> s
        }
    }
    // Android keeps no row for a shot deleted here: a revived one is added.
    val added = (plan.add + plan.revive.filterNot { it in here } + gone.filter { it in theirs }).filterNot { it in here }.distinct().mapNotNull { theirs[it] }
        .map { if (it.id in zero) it.copy(bagDebitG = 0f) else it }
    series += added
    return NextShots((added.map(rowOf) + kept).sortedByDescending { it.completedAtMs }, series)
}
