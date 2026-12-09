package coffee.crema.saver

import kotlin.random.Random

/** A pass is fixed until consumed. Fresh/updated images lead the next pass,
 *  other images are shuffled; removed images are skipped even mid-pass.
 *  Keep only bounded photo metadata, never decoded pixels here. */
internal class PhotoPass<T>(private val random: Random = Random.Default) {
    private var previous = emptySet<T>()
    private var pending = ArrayDeque<T>()
    private var last: T? = null

    fun next(newestFirst: List<T>): T? {
        val available = newestFirst.toSet()
        while (pending.isNotEmpty() && pending.first() !in available) pending.removeFirst()
        if (pending.isEmpty()) {
            val fresh = newestFirst.filter { it !in previous }
            val rest = newestFirst.filter { it in previous }.shuffled(random)
            pending = ArrayDeque(fresh + rest)
            previous = available
            // Avoid an immediate repeat across a pass boundary if possible.
            if (pending.size > 1 && pending.first() == last) pending.addLast(pending.removeFirst())
        }
        return pending.removeFirstOrNull().also { last = it }
    }
}
