package coffee.crema.ui

import coffee.crema.core.CremaBridge
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

/** A library profile whose yield is 36 g, as the core's desired profile. */
private const val PROFILE_36G =
    """{"id":"p","name":"p","source":"custom","dose":18,"yieldOut":36,"segments":[]}"""

/** The weight row's note is the core's: the shell shows it as given. */
class StopTargetsViewLabelTest {
    @Test
    fun theLabelIsTheCoresNote() {
        val note = "Scale stopped reporting. Crema will stop by water volume."
        assertEquals(note, StopTargetsView(weightBlocked = "scale-lost", weightBlockedNote = note).weightBlockedLabel)
        assertEquals(null, StopTargetsView().weightBlockedLabel)
    }

    @Test
    fun theCoresProjectionCarriesTheNote() {
        val bridge = CremaBridge()
        bridge.setDesiredProfile(PROFILE_36G, null, 0uL)
        val o = coreJson.parseToJsonElement(bridge.stopTargetsProjection()).jsonObject
        assertEquals("no-scale", o["weightBlocked"]?.jsonPrimitive?.contentOrNull)
        assertEquals("no scale", o["weightBlockedNote"]?.jsonPrimitive?.contentOrNull)
    }

    /** DECISIONS X13: a cup scale reporting slower than about 2 Hz is refused
     *  for stop-on-weight, and the weight row shows the core's note. */
    @Test
    fun aSlowScaleIsRefusedWithTheCoresNote() {
        val bridge = CremaBridge()
        bridge.setDesiredProfile(PROFILE_36G, null, 0uL)
        bridge.connectScale("BOOKOO_SC", emptyList())
        for (k in 0 until 8) {
            bridge.onNotification(coffee.crema.core.NotificationSource.SCALE_WEIGHT, bookooPacket(0), (k * 1_000).toULong())
        }
        val o = coreJson.parseToJsonElement(bridge.stopTargetsProjection()).jsonObject
        assertEquals("scale-too-slow", o["weightBlocked"]?.jsonPrimitive?.contentOrNull)
        val note = o["weightBlockedNote"]?.jsonPrimitive?.contentOrNull
        assertEquals("This scale reports too slowly for stop-on-weight", note)
        assertEquals(note, StopTargetsView(weightBlocked = "scale-too-slow", weightBlockedNote = note).weightBlockedLabel)
    }

    private fun bookooPacket(centigrams: Int): ByteArray {
        val p = ByteArray(20)
        val head = intArrayOf(0x03, 0x0B, 0, 0, 0, 0, '+'.code, centigrams shr 16 and 0xFF, centigrams shr 8 and 0xFF, centigrams and 0xFF)
        head.forEachIndexed { i, b -> p[i] = b.toByte() }
        p[19] = p.take(19).fold(0) { a, b -> a xor b.toInt() }.toByte()
        return p
    }
}
