package coffee.crema.ui.components

import kotlin.test.Test
import kotlin.test.assertEquals

/** A scale's label (#665): its name and the last four of its address. */
class ScaleLabelTest {

    @Test
    fun `a scale's short id is the last four of its address`() {
        assertEquals("…4F21", shortScaleId("C8:47:8C:0A:4f:21"))
        assertEquals("Skale II · …4F21", scaleLabel("Skale II", "C8:47:8C:0A:4F:21"))
        assertEquals("Scale", scaleLabel(null, null))
    }
}
