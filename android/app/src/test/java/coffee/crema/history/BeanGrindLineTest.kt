package coffee.crema.history

import coffee.crema.core.ShotBean
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** A history row's bean line: the bean and the grind, or no line at all. */
class BeanGrindLineTest {
    private fun shot(bean: ShotBean? = null, grind: String? = null) =
        StoredShot(id = "shot-1", completedAtMs = 1_700_000_000_000, durationMs = 22_000, bean = bean, grindSetting = grind)

    @Test fun `a row with no bean and no grind has no line, not a dash`() {
        assertNull(shot().beanGrindLine)
        assertNull(shot(bean = ShotBean(beanId = "b1", name = " ", roasterName = null)).beanGrindLine)
    }

    @Test fun `the bean and the grind it was pulled at`() {
        assertEquals("Example Roaster · Example Bag · Grind 12", shot(ShotBean(beanId = "b1", name = "Example Bag", roasterName = "Example Roaster"), "12").beanGrindLine)
        assertEquals("Grind 12", shot(grind = "12").beanGrindLine)
        assertEquals("Example Bag", shot(ShotBean(beanId = "b1", name = "Example Bag")).beanGrindLine)
    }
}
