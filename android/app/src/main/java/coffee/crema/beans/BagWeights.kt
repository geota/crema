package coffee.crema.beans

import coffee.crema.core.Bean

/**
 * One bag's weight, set: a debit, a move, a typed number, an import or a
 * restore. [from]: the weight it was worked out from, when the bag may have
 * moved since ([over]).
 */
data class BagWeightSet(val beanId: String, val remaining: Float?, val bagSize: Float?, val from: BagWeightSet? = null) {
    /** Over the weight the bag has now: only a number that differs from [from]'s is set. */
    internal fun over(held: BagWeightSet?): BagWeightSet = if (from == null || held == null) this else BagWeightSet(
        beanId,
        if (remaining == from.remaining) held.remaining else remaining,
        if (bagSize == from.bagSize) held.bagSize else bagSize,
    )
}

/** This bag's weight as a set; with [left], what a debit or a move leaves in it. */
internal fun Bean.weightSet(left: Float? = remaining) = BagWeightSet(id, left, bagSize)

/**
 * The one way a bag's weight changes (X70): these bags, saved over [held],
 * the ones there are now. A bag already there keeps the weight it has,
 * whatever its row here says, unless [sets] names it: an ordinary save, even
 * of an old copy of a bag, can't change a weight. A bag that enters the
 * library (a deleted one that comes back too) has its row's weight. Web's
 * `saveLibrary` is the same rule.
 */
internal fun List<Bean>.savedOver(held: List<Bean>, sets: List<BagWeightSet> = emptyList()): List<Bean> {
    val weights = held.filter { it.deletedAt == null }.associateTo(HashMap()) { it.id to it.weightSet() }
    sets.associateByTo(weights) { it.beanId }
    return map { bean ->
        val w = weights[bean.id]?.takeIf { bean.deletedAt == null } ?: return@map bean
        // An untracked bag has no numbers here, and zeros in history.db.
        if ((w.remaining ?: 0f) == (bean.remaining ?: 0f) && (w.bagSize ?: 0f) == (bean.bagSize ?: 0f)) bean else bean.copy(remaining = w.remaining, bagSize = w.bagSize)
    }
}

/** These bags with those [sets] names stamped as edited at [atMs]. */
internal fun List<Bean>.stampedFor(sets: List<BagWeightSet>, atMs: Long): List<Bean> {
    val ids = sets.mapTo(HashSet()) { it.beanId }
    return map { if (it.id in ids && it.deletedAt == null) it.copy(updatedAt = atMs) else it }
}
