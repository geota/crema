package coffee.crema.saver

import kotlinx.coroutines.test.runTest
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

class SaverImageDecoderTest {
    @Test fun `bounded stream accepts exact encoded limit`() = runTest {
        val input = ByteArray(65_536) { 42 }
        val out = ByteArrayOutputStream()
        stageSaverInput(ByteArrayInputStream(input), out, input.size.toLong())
        assertContentEquals(input, out.toByteArray())
    }

    @Test fun `bounded stream reads at most one extra byte and never stages it`() = runTest {
        val input = ByteArrayInputStream(ByteArray(65_600))
        val out = ByteArrayOutputStream()
        assertFailsWith<IOException> { stageSaverInput(input, out, 65_536) }
        assertEquals(65_536, out.size())
        assertEquals(63, input.available())
    }

    @Test fun `original dimension and pixel limits admit large phone photos and reject excessive raster sizes`() {
        assertTrue(saverSourceDimensionsAllowed(10_000, 5_000))
        assertTrue(saverSourceDimensionsAllowed(10_000, 10_000))
        assertFalse(saverSourceDimensionsAllowed(10_000, 10_001))
        assertFalse(saverSourceDimensionsAllowed(SAVER_ORIGINAL_EDGE + 1, 1))
        assertFalse(saverSourceDimensionsAllowed(0, 20))
        assertFalse(saverSourceDimensionsAllowed(Int.MAX_VALUE, Int.MAX_VALUE))
    }
}
