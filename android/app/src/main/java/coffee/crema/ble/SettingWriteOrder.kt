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
 * on the link, retry included, it is dropped if a newer write of that setting
 * was delivered, or if the link it was issued for is gone. Nothing waits, and
 * an older write whose newer one failed or was held still goes out.
 */
class SettingWriteOrder {
    private val issued = AtomicLong()

    /** The newest write of each setting this link's DE1 took; a new map per link. */
    @Volatile
    private var delivered = ConcurrentHashMap<List<Any>, Long>()

    /** Why a write was dropped. */
    enum class Drop(val why: String) {
        /** The DE1 holds a newer value. */
        SUPERSEDED("a newer one was delivered"),

        /** Surely not written: it was for a DE1 that has gone. */
        LINK_LOST("its connection ended"),

        /** Surely not written: refused at its turn, or before it (no link, a
         *  firmware update, a DE1 that isn't Idle for an idle-only packet). */
        REFUSED("it was refused"),
    }

    /** One setting write's place. Ask and tell while holding the link, so no
     *  other write goes between a delivery and its record. */
    inner class Place internal constructor(private val setting: List<Any>, private val number: Long) {
        private val link = delivered

        /** Why the write was dropped, or null. */
        @Volatile
        var dropped: Drop? = null
            private set

        /** At the write's turn: why to drop it, or null to write it. */
        fun drop(): Drop? {
            dropped = when {
                link !== delivered -> Drop.LINK_LOST
                (link[setting] ?: 0L) > number -> Drop.SUPERSEDED
                else -> null
            }
            return dropped
        }

        /** Nothing was sent, whatever the order says. */
        fun refused() {
            dropped = Drop.REFUSED
        }

        /** The DE1 took the write, or may have: it timed out. An older write
         *  must not land on top of either. */
        fun delivered() {
            link.merge(setting, number, ::maxOf)
        }
    }

    /** The place of a write of [target], null when it isn't a setting. Call in
     *  the order the core issued the writes. */
    fun place(target: WriteTarget, data: List<UByte>): Place? {
        val setting: List<Any> = when (target) {
            // One characteristic, and each packet carries every steam and
            // hot-water setting: a newer one replaces an older one whole.
            WriteTarget.De1ShotSettings, WriteTarget.De1ShotSettingsWhenIdle -> listOf(WriteTarget.De1ShotSettings)
            // `[length, address × 3, value…]`: a setting per register.
            WriteTarget.De1MmrWrite -> {
                val address = data.drop(1).take(3)
                if (address in WAKE_TABLE) return null
                listOf(target, address)
            }
            WriteTarget.De1WaterLevels -> listOf(target)
            else -> return null
        }
        return Place(setting, issued.incrementAndGet())
    }

    /** The link dropped: the next DE1 holds none of it. */
    fun linkLost() {
        delivered = ConcurrentHashMap()
    }

    internal companion object {
        /** A Bengle's wake table, loaded by several writes to these two: every
         *  entry to one register, and a clear then an enable to the other.
         *  Dropping some of them would mix two tables. De1SubscriptionTest
         *  checks them against the core's. */
        val WAKE_TABLE = setOf(
            listOf<UByte>(0x80u, 0x38u, 0xC4u), // MmrRegister::ScheduleEntry
            listOf<UByte>(0x80u, 0x38u, 0xC8u), // MmrRegister::ScheduleControl
        )
    }
}
