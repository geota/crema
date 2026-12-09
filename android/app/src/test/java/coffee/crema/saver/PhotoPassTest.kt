package coffee.crema.saver

import android.app.Application
import android.net.Uri
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.random.Random
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNull

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class PhotoPassTest {
    private val tree = Uri.parse("content://test.documents/tree/folder")
    private fun photo(id: String, time: Long) = FolderPhoto(tree, id, time)

    @Test fun `fresh photos lead new pass and old photos do not repeat within it`() {
        val a = photo("a", 3)
        val b = photo("b", 2)
        val c = photo("c", 1)
        val new = photo("new", 4)
        val pass = PhotoPass<FolderPhoto>(Random(42))
        val initial = listOf(a, b, c)
        assertEquals(a, pass.next(initial))
        // A later scan adds a photo; finish the old pass first.
        val added = listOf(new, a, b, c)
        assertEquals(b, pass.next(added))
        assertEquals(c, pass.next(added))
        assertEquals(new, pass.next(added))
        assertEquals(initial.toSet(), List(3) { pass.next(added) }.toSet())
    }

    @Test fun `removed photos are skipped and a new pass avoids an immediate repeat`() {
        val a = photo("a", 3)
        val b = photo("b", 2)
        val c = photo("c", 1)
        val pass = PhotoPass<FolderPhoto>(Random(42))
        assertEquals(a, pass.next(listOf(a, b, c)))
        assertEquals(c, pass.next(listOf(a, c)))
        assertNotEquals(c, pass.next(listOf(a, c)))
        assertNull(pass.next(emptyList()))
    }
}
