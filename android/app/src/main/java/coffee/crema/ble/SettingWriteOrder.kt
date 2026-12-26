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
 * Every setting write is numbered as its output is applied ([place]). Two
 * outputs can be applied the other way round than the core made them, so of
 * two packets that carry the core's own number, that one decides. At its turn
 * on the link, retry included, it is dropped if a newer write of that setting
 * was delivered on the same link. Nothing waits, and an older write whose newer
 * one failed or was held still goes out.
 */
class SettingWriteOrder {
    private val issued = AtomicLong()

    /** The newest writes of a setting the DE1 took, by [Place]'s numbers; 0: none. */
    internal data class Newest(val plain: Long = 0, val tokened: Long = 0, val core: Long = 0)

    /** The newest writes of each setting the DE1 took on [link]. The next
     *  link's DE1 holds none of it. */
    private class Delivered(val link: BleLink) : ConcurrentHashMap<List<Any>, Newest>()

    private var latest = Delivered(BleLink.None)

    @Synchronized
    private fun on(link: BleLink): Delivered = when {
        link === latest.link -> latest
        link.ended -> Delivered(link) // goes nowhere: no word on the link there is
        else -> Delivered(link).also { latest = it }
    }

    /** Why a write was dropped. */
    enum class Drop(val why: String) {
        /** The DE1 holds a newer value. */
        SUPERSEDED("a newer one was delivered"),

        /** Surely not written: refused at its turn, or before it (no link, or
         *  its own has ended, a firmware update, a DE1 that isn't Idle for an idle-only packet). */
        REFUSED("it was refused"),
    }

    /** One setting write's place. Ask and tell while holding the link, so no
     *  other write goes between a delivery and its record. */
    class Place internal constructor(
        private val setting: List<Any>,
        /** Its place among the outputs applied. */
        private val number: Long,
        /** The core's own number for it, if it has one. */
        private val core: Long?,
        private val delivered: MutableMap<List<Any>, Newest>,
    ) {
        /** Why the write was dropped, or null. */
        @Volatile
        var dropped: Drop? = null
            private set

        /** At the write's turn: why to drop it, or null to write it. */
        fun drop(): Drop? {
            dropped = Drop.SUPERSEDED.takeIf { supersededBy(delivered[setting] ?: Newest()) }
            return dropped
        }

        private fun supersededBy(newest: Newest): Boolean =
            newest.plain > number || if (core != null) newest.core > core else newest.tokened > number

        /** Nothing was sent, whatever the order says. */
        fun refused() {
            dropped = Drop.REFUSED
        }

        /** The DE1 took the write, or may have: it timed out. An older write
         *  must not land on top of either. */
        fun delivered() {
            val now = if (core == null) Newest(plain = number) else Newest(tokened = number, core = core)
            delivered.merge(setting, now) { a, b -> Newest(maxOf(a.plain, b.plain), maxOf(a.tokened, b.tokened), maxOf(a.core, b.core)) }
        }
    }

    /** The place of a write of [target] for [link], null when it isn't a
     *  setting. [token]: the core's name for the write. Call as the outputs
     *  are applied. */
    fun place(target: WriteTarget, data: List<UByte>, link: BleLink, token: String? = null): Place? {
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
        // `packet-N`: the core counts N up over all its writes.
        val core = token?.takeIf { target == WriteTarget.De1ShotSettingsWhenIdle }?.removePrefix("packet-")?.toLongOrNull()
        return Place(setting, issued.incrementAndGet(), core, on(link))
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
