package coffee.crema.ui.phone

import coffee.crema.core.builtinCremaProfiles
import coffee.crema.profiles.CremaProfile
import coffee.crema.ui.coreJson
import kotlinx.serialization.builtins.ListSerializer
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/**
 * The phone Ready card's "Est. time" (#1132) for real built-ins, through this
 * shell's own profile model: a field it dropped (a step's exit weight) would
 * change the answer. The rule's edges are the shared vectors
 * (`estimated_shot_seconds.json`).
 */
class EstimatedShotTimeTest {
    private val builtins = coreJson.decodeFromString(ListSerializer(CremaProfile.serializer()), builtinCremaProfiles())

    private fun estimate(name: String) = estimatedShotSeconds(builtins.first { it.name == name })

    @Test
    fun setTimesAddUp() {
        assertEquals(51, estimate("Default"))
        assertEquals(150, estimate("Pour over basket/V60 20g in, 340g out"))
    }

    @Test
    fun stepLimitsGiveNoEstimate() {
        assertNull(estimate("Gagné/Adaptive Allongé 94C v1.0"))
        assertNull(estimate("A-Flow / default-like-dflow"), "its long soak ends on a weight")
        assertNull(estimatedShotSeconds(CremaProfile()), "no steps")
    }
}
