package coffee.crema.beans

import coffee.crema.core.Bean

/** One bag's weight, set: a debit, a move, a typed number, an import or a restore. */
data class BagWeightSet(val beanId: String, val remaining: Float?, val bagSize: Float?)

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
        if (w.remaining == bean.remaining && w.bagSize == bean.bagSize) bean else bean.copy(remaining = w.remaining, bagSize = w.bagSize)
    }
}

/** Those of [weights] that differ from what these bags have now; an untracked bag's missing weight is 0. */
internal fun List<Bean>.setsFor(weights: List<BagWeightSet>): List<BagWeightSet> {
    val here = filter { it.deletedAt == null }.associateBy { it.id }
    return weights.filter { w ->
        here[w.beanId]?.let { (it.remaining ?: 0f) != (w.remaining ?: 0f) || (it.bagSize ?: 0f) != (w.bagSize ?: 0f) } == true
    }
}

/** These bags with those [sets] names stamped as edited at [atMs]. */
internal fun List<Bean>.stampedFor(sets: List<BagWeightSet>, atMs: Long): List<Bean> {
    val ids = sets.mapTo(HashSet()) { it.beanId }
    return map { if (it.id in ids && it.deletedAt == null) it.copy(updatedAt = atMs) else it }
}
