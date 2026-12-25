package coffee.crema.history

import coffee.crema.core.DeletedShot
import coffee.crema.core.DeletingShot
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** The ledger's rule is the core's (#723; vectors in ConformanceTest): its key and its cap, through the FFI. */
class DeletedShotLedgerTest {
    @Test
    fun `an entry is the import key, a whole second and the bag trimmed and lowercased`() {
        val l = recordDeletedShots(emptyList(), listOf(DeletingShot(1_700_000_123_456, "  Kenya ")), 9)
        assertEquals(listOf(DeletedShot(1_700_000_123_000, "kenya", 9)), l)
    }

    @Test
    fun `an entry with an id keeps the exact time, one per shot (#1013)`() {
        val l = recordDeletedShots(
            emptyList(),
            listOf(DeletingShot(1_700_000_000_100, "Kenya", shotId = "shot-a"), DeletingShot(1_700_000_000_900, " kenya ", shotId = "shot-b")),
            9,
        )
        assertEquals(
            listOf(DeletedShot(1_700_000_000_900, "kenya", 9, shotId = "shot-b"), DeletedShot(1_700_000_000_100, "kenya", 9, shotId = "shot-a")),
            l,
        )
    }

    @Test
    fun `the cap trims the oldest deletes`() {
        val full = (0 until 5000).map { DeletedShot(it * 1000L, "", it.toLong()) }
        val l = recordDeletedShots(full, listOf(DeletingShot(99_999_000, "new")), 1_000_000)
        assertEquals(5000, l.size)
        assertEquals("new", l.first().beanName)
        assertTrue(l.none { it.deletedAt == 0L }, "the oldest went")
    }
}
