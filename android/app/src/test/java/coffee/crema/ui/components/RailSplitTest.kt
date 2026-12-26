package coffee.crema.ui.components

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coffee.crema.ui.GrinderDot
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/**
 * The tablet rail's Devices entry (brew-modes spec §1): Scale and Grinder when
 * the rail fits every item and both pips without scrolling, else one Devices
 * item opening the tab used last. The phone's bottom bar is unchanged.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h1200dp")
// Real text metrics: the legacy mode measures labels far taller than a device does.
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class RailSplitTest {

    @get:Rule val compose = createComposeRule()

    private var navs = mutableListOf<String>()
    private var tab by mutableStateOf("scale")
    private var active by mutableStateOf("brew")

    private var shownHeight by mutableStateOf(800.dp)
    private var shownPips by mutableStateOf(2)
    private var shownFontScale by mutableStateOf(1f)
    private var shown = false

    /** The rail at [height] with [pips]: DE1 and Scale, then Dose, Grinder and Probe. Call again to resize it. */
    private fun rail(height: Dp, pips: Int = 2, fontScale: Float = 1f) {
        shownHeight = height
        shownPips = pips
        shownFontScale = fontScale
        if (!shown) {
            shown = true
            compose.setContent {
                CremaTheme {
                    CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, shownFontScale)) {
                        Box(Modifier.height(shownHeight)) {
                            CremaNavigationRail(
                                active = active,
                                onNav = { navs += it; active = it },
                                machineConnected = false,
                                scaleConnected = false,
                                devicesTab = tab,
                                onOpenDevicesTab = { tab = it },
                                doseScaleConnected = false.takeIf { shownPips > 2 },
                                grinderDot = GrinderDot.OFF.takeIf { shownPips > 3 },
                                probeDot = GrinderDot.OFF.takeIf { shownPips > 4 },
                            )
                        }
                    }
                }
            }
        }
        compose.waitForIdle()
    }

    /** The node for a rail item: its label (regular) or its accessible name (compact). */
    private fun item(label: String, compact: Boolean): SemanticsNodeInteraction =
        if (compact) compose.onNodeWithContentDescription(label) else compose.onNodeWithText(label)

    /** The rail item [label]'s selectable node (the M3 item merges its label). */
    private fun selectable(label: String, compact: Boolean): SemanticsNodeInteraction =
        compose.onNode(
            (if (compact) hasContentDescription(label) else hasText(label)) and
                SemanticsMatcher.keyIsDefined(SemanticsProperties.Selected),
            useUnmergedTree = false,
        )

    @Test
    fun `the item lists split Devices into Scale and Grinder`() {
        assertEquals(
            listOf("Brew", "Library", "Beans", "History", "Scale", "Grinder", "Settings"),
            railItems(split = true).map { it.label },
        )
        assertEquals(
            listOf("Brew", "Library", "Beans", "History", "Devices", "Settings"),
            railItems(split = false).map { it.label },
        )
        assertEquals(listOf("scale", "grinder"), railItems(true).mapNotNull { it.devicesTab })
        assertTrue(railItems(true).filter { it.devicesTab != null }.all { it.id == "scale" })
    }

    @Test
    fun `a split item lights only while Devices shows its tab`() {
        val (scale, grinder) = railItems(true).filter { it.devicesTab != null }
        assertTrue(railItemSelected(scale, "scale", "scale"))
        assertFalse(railItemSelected(grinder, "scale", "scale"))
        assertTrue(railItemSelected(grinder, "scale", "grinder"))
        assertFalse(railItemSelected(scale, "scale", "grinder"))
        // Another page: neither lights, whatever the remembered tab.
        assertFalse(railItemSelected(scale, "brew", "scale"))
        assertFalse(railItemSelected(grinder, "brew", "grinder"))
        // The single Devices item lights on either tab.
        val devices = railItems(false).first { it.label == "Devices" }
        assertTrue(railItemSelected(devices, "scale", "grinder"))
        assertTrue(railItemSelected(devices, "scale", "scale"))
    }

    @Test
    fun `each layout starts at the height it needs`() {
        for (pips in 2..5) {
            val split = regularRailNeedsDp(7, pips)
            val whole = regularRailNeedsDp(6, pips)
            val icons = compactRailNeedsDp(7, pips)
            assertEquals(RailLayout(RailDensity.Regular, split = true), railLayout(split, pips))
            assertEquals(RailLayout(RailDensity.Regular, split = false), railLayout(split - 0.5f, pips))
            assertEquals(RailLayout(RailDensity.Regular, split = false), railLayout(whole, pips))
            assertEquals(RailLayout(RailDensity.Compact, split = true), railLayout(whole - 0.5f, pips))
            assertEquals(RailLayout(RailDensity.Compact, split = true), railLayout(icons, pips))
            assertEquals(RailLayout(RailDensity.Compact, split = false), railLayout(icons - 0.5f, pips))
        }
    }

    @Test
    fun `a 10 inch tablet keeps every labelled item under a banner`() {
        // Shots_10in: 800dp, of which the backup banner takes ≈78. DE1, Brew, Dose, Grinder.
        assertEquals(RailLayout(RailDensity.Regular, split = true), railLayout(722f, pips = 4))
        assertEquals(RailLayout(RailDensity.Regular, split = true), railLayout(800f, pips = 5))
    }

    /** Every item of [layout] is drawn whole, with the last one above the DE1 pip, and the last pip is on screen. */
    private fun assertWhole(layout: RailLayout, at: String) {
        val compact = layout.density == RailDensity.Compact
        for (label in railItems(layout.split).map { it.label }) {
            val item = item(label, compact)
            val whole = item.getUnclippedBoundsInRoot()
            assertTrue(whole.bottom > whole.top, "$label has a size $at")
            assertEquals(whole, item.getBoundsInRoot(), "$label is clipped $at")
        }
        val last = item("Settings", compact).getUnclippedBoundsInRoot().bottom
        val pip = compose.onNodeWithText("DE1", useUnmergedTree = true).getBoundsInRoot().top
        assertTrue(last <= pip, "Settings ($last) runs into the DE1 pip ($pip) $at")
        val lastPip = compose.onNodeWithText(listOf("SCALE", "DOSE", "GRINDER", "PROBE")[shownPips - 2], useUnmergedTree = true)
        assertEquals(lastPip.getUnclippedBoundsInRoot(), lastPip.getBoundsInRoot(), "the last pip is clipped $at")
    }

    @Test
    fun `at the height each layout starts from, every item and pip is whole`() {
        for (fontScale in listOf(1f, 1.3f, 2f)) for (pips in 2..5) {
            for (needs in listOf(
                regularRailNeedsDp(7, pips, fontScale), regularRailNeedsDp(6, pips, fontScale),
                compactRailNeedsDp(7, pips, fontScale), compactRailNeedsDp(6, pips, fontScale),
            )) {
                rail(needs.dp, pips, fontScale)
                assertWhole(railLayout(needs, pips, fontScale), "at ${needs}dp, $pips pips, font $fontScale")
            }
        }
    }

    @Test
    fun `a shorter rail keeps its pips and scrolls the icons`() {
        rail((compactRailNeedsDp(6, 5) - 60f).dp, pips = 5)
        val probe = compose.onNodeWithText("PROBE", useUnmergedTree = true)
        assertEquals(probe.getUnclippedBoundsInRoot(), probe.getBoundsInRoot())
        item("Settings", true).performScrollTo().assertIsDisplayed()
    }

    @Test
    fun `Grinder opens Devices on its tab and lights alone`() {
        rail(800.dp)
        selectable("Brew", false).assertIsSelected()
        item("Grinder", false).performClick()
        compose.waitForIdle()
        assertEquals(listOf("scale"), navs)
        assertEquals("grinder", tab)
        selectable("Grinder", false).assertIsSelected()
        selectable("Scale", false).assertIsNotSelected()
        selectable("Brew", false).assertIsNotSelected()

        item("Scale", false).performClick()
        compose.waitForIdle()
        assertEquals(listOf("scale", "scale"), navs)
        assertEquals("scale", tab)
        selectable("Scale", false).assertIsSelected()
        selectable("Grinder", false).assertIsNotSelected()
    }

    @Test
    fun `switching the tab inside Devices moves the highlight`() {
        active = "scale"
        rail(800.dp)
        selectable("Scale", false).assertIsSelected()
        compose.runOnIdle { tab = "grinder" }
        selectable("Grinder", false).assertIsSelected()
        selectable("Scale", false).assertIsNotSelected()
    }

    @Test
    fun `the single Devices item opens the last tab and lights on either`() {
        tab = "grinder"
        rail(570.dp)
        item("Devices", false).performClick()
        compose.waitForIdle()
        assertEquals(listOf("scale"), navs)
        assertEquals("grinder", tab, "the remembered tab is kept")
        selectable("Devices", false).assertIsSelected()
    }

    @Test
    fun `compact split items open their tab too`() {
        rail(compactRailNeedsDp(7, 2).dp)
        item("Grinder", true).performClick()
        compose.waitForIdle()
        assertEquals("grinder", tab)
        selectable("Grinder", true).assert(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))
    }
}
