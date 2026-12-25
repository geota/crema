package coffee.crema.ui

import coffee.crema.beans.BagWeightSet
import coffee.crema.beans.weightSet
import coffee.crema.core.Bean
import coffee.crema.core.ShotBagMoveInput
import coffee.crema.core.resettleRemaining
import coffee.crema.core.resettledBagDebit
import coffee.crema.history.ShotRow

/** What an edit of a stored shot does to its bags: the weights it [sets], what the row now records as taken, and the bag it [emptied]. */
internal class ShotBags(val sets: List<BagWeightSet>, val bagDebit: Float?, val emptied: Bean?)

/**
 * What changing [row] into [next] does to [beans], the bags as they stand, or
 * null when the core refuses the move.
 *
 * The bags follow the row's recorded take (`bagDebitG`), never a weight
 * difference: a new bag is the core's `shot_bag_move` with the dose the row
 * has (the old bag gets back what the row took, the new bag gives what a
 * recorded shot would), then a new dose is the core's `resettleRemaining` on
 * the bag the shot now names. A replay, a mirror copy of the hub's shot, or an
 * older row a remote can't tell from one ([legacyMirrorRow]) moves no bag.
 */
internal fun shotBags(beans: List<Bean>, row: ShotRow, next: ShotRow, legacyMirrorRow: Boolean): ShotBags? {
    fun held(id: String?) = id?.let { b -> beans.firstOrNull { it.id == b && it.deletedAt == null } }
    val left = LinkedHashMap<String, Float>()
    val from = held(row.bean?.beanId)
    val to = held(next.bean?.beanId)
    var bagDebit = row.bagDebitG
    if (row.bean?.beanId != next.bean?.beanId) {
        val plan = shotBagMove(
            ShotBagMoveInput(
                fromBagId = row.bean?.beanId,
                fromBag = from?.weight(),
                toBagId = next.bean?.beanId,
                toBag = to?.weight(),
                bagDebit = row.bagDebitG,
                // The dose the row took with; a new one re-settles below.
                doseG = row.doseG,
                // Deprecated in the core (read as `mirrorRow`).
                remote = false,
                replay = row.replay,
                mirrorCopy = row.mirrorCopy,
                mirrorRow = legacyMirrorRow,
            ),
        ) ?: return null
        if (plan.moves) {
            if (from != null) plan.fromRemaining?.let { left[from.id] = it }
            if (to != null) plan.toRemaining?.let { left[to.id] = it }
            bagDebit = plan.bagDebit
        }
    }
    if (row.doseG != next.doseG && to != null && !row.replay && !row.mirrorCopy && !legacyMirrorRow) {
        val rem = left[to.id] ?: to.remaining ?: 0f
        val size = to.bagSize ?: 0f
        val old = row.doseG ?: 0f
        val new = next.doseG ?: 0f
        val taken = bagDebit
        bagDebit = resettledBagDebit(rem, size, taken, old, new)
        resettleRemaining(rem, size, taken, old, new)?.let { left[to.id] = it }
    }
    return ShotBags(
        sets = listOfNotNull(from, to).distinctBy { it.id }.mapNotNull { bag -> left[bag.id]?.let(bag::weightSet) },
        bagDebit = bagDebit,
        // Where the new bag ends up, once: a move that empties it but a smaller
        // dose that leaves grams is no empty bag, and a dose alone that empties it is one.
        emptied = to?.takeIf { left[it.id] == 0f && (it.remaining ?: 0f) > 0f },
    )
}
