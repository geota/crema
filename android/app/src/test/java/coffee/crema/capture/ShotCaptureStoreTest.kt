package coffee.crema.capture

import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The per-shot capture files (#645): their own directory, atomic writes. */
class ShotCaptureStoreTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test fun `a capture is kept under the shot's id and read back`() {
        val store = ShotCaptureStore(tmp.newFolder("shot-captures"))
        store.write("shot:a/1", "{\"t\":1}\n")
        assertTrue(store.has("shot:a/1"))
        assertEquals("{\"t\":1}\n", store.read("shot:a/1"))
        assertEquals(setOf("shot:a/1"), store.ids())
        store.write("empty", "  ")
        assertFalse(store.has("empty"), "an empty slice writes nothing")
    }

    @Test fun `a delete takes only the named captures`() {
        val store = ShotCaptureStore(tmp.newFolder("shot-captures"))
        store.write("a", "x\n"); store.write("b", "y\n")
        store.delete(listOf("a", "missing"))
        assertEquals(setOf("b"), store.ids())
        assertNull(store.read("a"))
    }

    @Test fun `erase leaves no file anywhere under the directory`() {
        val dir = tmp.newFolder("shot-captures")
        val store = ShotCaptureStore(dir)
        store.write("a", "x\n"); store.write("b", "y\n")
        java.io.File(dir, "stray.tmp").writeText("left over")
        assertEquals(3, store.erase())
        assertFalse(dir.exists())
        assertTrue(store.ids().isEmpty())
    }
}
