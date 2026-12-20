package coffee.crema.ble

import coffee.crema.core.WriteTarget
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/**
 * Keeps an older write of a DE1 setting from landing on top of a newer one
 * (#1143, #848).
 *
 * Each core output's writes run on their own coroutine, and a write joins the
 * link's queue only once the one before it is done. So an edit made during the
 * connect sweep can overtake the sweep's older write of the same setting, and
 * a failed write's retry can come after a newer write. The core has already
 * moved on to the new value, so nothing would put it right.
 *
 * Every setting write is numbered as the core issues it ([place]). At its turn
 * on the link, retry included, it is skipped if a newer write of that setting
 * was delivered on this link. Nothing waits, and an older write whose newer one
 * failed or was held still goes out.
 */
class SettingWriteOrder {
    private val issued = AtomicLong()

    /** The newest write of each setting this link's DE1 took; a new map per link. */
    @Volatile
    private var delivered = ConcurrentHashMap<List<Any>, Long>()

    /** One setting write's place. Ask and tell while holding the link, so no
     *  other write goes between a delivery and its record. */
    class Place internal constructor(
        private val setting: List<Any>,
        private val number: Long,
        /** Its own link's: a write that ends after the link dropped says
         *  nothing of the next DE1. */
        private val onLink: ConcurrentHashMap<List<Any>, Long>,
    ) {
        /** The write was skipped: the DE1 holds a newer value. */
        @Volatile
        var skipped = false
            private set

        /** At the write's turn: whether to skip it. */
        fun skip(): Boolean {
            skipped = (onLink[setting] ?: 0L) > number
            return skipped
        }

        /** The DE1 took the write. */
        fun delivered() {
            onLink.merge(setting, number, ::maxOf)
        }
    }

    /** The place of a write of [target], null when it isn't a setting. Call in
     *  the order the core issued the writes. */
    fun place(target: WriteTarget, data: List<UByte>): Place? {
        val setting: List<Any> = when (target) {
            // One characteristic, and each packet carries every steam and
            // hot-water setting: a newer one replaces an older one whole.
            WriteTarget.De1ShotSettings, WriteTarget.De1ShotSettingsWhenIdle -> listOf(WriteTarget.De1ShotSettings)
            // `[length, address × 3, value…]`: a setting per register. A
            // Bengle's wake table sends all its entries to one register: they
            // go in order, and a newer table's replace the rest of an older one's.
            WriteTarget.De1MmrWrite -> listOf(target, data.drop(1).take(3))
            WriteTarget.De1WaterLevels -> listOf(target)
            else -> return null
        }
        return Place(setting, issued.incrementAndGet(), delivered)
    }

    /** The link dropped: the next DE1 holds none of it. */
    fun linkLost() {
        delivered = ConcurrentHashMap()
    }
}
