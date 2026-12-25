package coffee.crema.ui

import coffee.crema.beans.newBean
import coffee.crema.beans.newRoaster
import coffee.crema.beans.weightSet
import coffee.crema.history.StoredShot
import coffee.crema.history.row
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A plain update can't change the rows, and an edit works on the current ones
 * (geota/crema#324). That an edit built from a list the state handed out
 * doesn't compile is the type's job: [BeanRows] is not a [BeanView]. The shot
 * history's rows aren't in the UI state at all from #310 A3b: the store's
 * memory holds them, and its edits work on the rows as they stand
 * (`HistorySyncReadsTest`).
 */
class RowEditsTest {
    private fun shot(id: String, rating: Int? = null) =
        StoredShot(id = id, completedAtMs = 1, durationMs = 30_000, rating = rating).row()

    private val bean = newBean("Bag", null, roastLevel = null, roastedOn = null, nowMs = 1)
    private val roaster = newRoaster("Onyx", 1)

    private fun store() = UiStore(
        MainUiState(beans = rowViewOf(listOf(bean)), roasters = rowViewOf(listOf(roaster))),
    )

    /** #488 review S5: the state hides a bag tombstone, an edit still holds it. */
    @Test
    fun `a bag tombstone is hidden from the state and kept by an edit`() {
        val ui = store()
        val gone = bean.copy(id = "bean:gone", visualizerId = "b1", deletedAt = 5)
        ui.edit({ it.copy(beans = it.beans.with(it.beans + gone)) })
        assertEquals(listOf(bean), ui.value.beans.toList())
        assertEquals(listOf(bean, gone), ui.value.beans.withTombstones())
        // A change to the hidden row alone still lands.
        ui.edit({ it.copy(beans = it.beans.mapped { b -> if (b.id == gone.id) b.copy(deletedAt = 9) else b }) })
        assertEquals(9L, ui.value.beans.withTombstones().last().deletedAt)
        assertEquals("the library file keeps it", 2, ui.value.libraryFile().beans.size)
    }

    /** X70: an edit made from an old copy of a bag lands, but its weight. */
    @Test
    fun `an ordinary edit can't change the weight of a bag already here`() {
        val ui = store()
        val old = ui.value.beans.single()
        ui.edit({ it.setting(listOf(old.weightSet(82f)), atMs = 7) })
        ui.edit({ it.copy(beans = it.beans.with(listOf(old.copy(name = "Renamed", bagSize = 1000f)))) })
        val now = ui.value.beans.single()
        assertEquals("Renamed", now.name)
        assertEquals(82f, now.remaining)
        assertEquals(old.bagSize, now.bagSize)
        assertEquals("the library file too", 82f, ui.librarySnapshot().library.beans.single().remaining)
    }

    @Test
    fun `a bag that enters the library brings its own weight, a deleted one that comes back too`() {
        val ui = store()
        val gone = bean.copy(id = "bean:gone", remaining = 5f, deletedAt = 5)
        ui.edit({ it.copy(beans = it.beans.with(it.beans + gone + bean.copy(id = "new", remaining = 33f))) })
        ui.edit({ it.copy(beans = it.beans.mapped { b -> if (b.id == gone.id) b.copy(remaining = 60f, deletedAt = null) else b }) })
        assertEquals(mapOf(bean.id to bean.remaining, "bean:gone" to 60f, "new" to 33f), ui.value.beans.associate { it.id to it.remaining })
    }

    @Test
    fun `stale_beans_copy_has_no_effect`() {
        val ui = store()
        val s = ui.value
        ui.edit({ it.copy(beans = it.beans.mapped { row -> row.copy(name = "Edited") }) })

        ui.update { it.copy(beans = s.beans, status = "kept") }

        assertEquals("the edit stands", "Edited", ui.value.beans.single().name)
        assertEquals("the rest of the copy lands", "kept", ui.value.status)
    }

    @Test
    fun `a plain update can't change the beans or the roasters either`() {
        val ui = store()
        val s = ui.value
        ui.edit({ it.copy(beans = it.beans.with(emptyList()), roasters = it.roasters.with(emptyList())) })
        ui.update { it.copy(beans = s.beans, roasters = s.roasters) }
        assertTrue(ui.value.beans.isEmpty())
        assertTrue(ui.value.roasters.isEmpty())
    }

    @Test
    fun `an edit starts from the rows as they stand, and lands the rest in one write`() {
        val ui = store()
        val other = bean.copy(id = "b")
        ui.edit({ it.copy(beans = it.beans.with(it.beans + other)) })
        ui.edit(
            { it.copy(beans = it.beans.filtered { row -> row.id != bean.id }) },
            { it.copy(status = "both") },
        )
        assertEquals(listOf("b"), ui.value.beans.map { it.id })
        assertEquals("both", ui.value.status)
    }

    @Test
    fun `an update that leaves the rows alone is the transform's own result`() {
        val ui = store()
        val before = ui.value
        ui.update { it }
        assertTrue(ui.value === before)
    }

    @Test
    fun `rows read as a list and compare as one`() {
        val view = rowViewOf(listOf(shot("a"), shot("b")))
        assertEquals(listOf(shot("a"), shot("b")), view)
        assertEquals(2, view.size)
        assertEquals("b", view[1].id)
        assertFalse(view.isEmpty())
        assertEquals(view, rowViewOf(listOf(shot("a"), shot("b"))))
    }
}
