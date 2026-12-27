package coffee.crema.ui.components

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import coffee.crema.beans.addContainer
import coffee.crema.core.Container
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerEdit
import coffee.crema.core.ContainerShape
import coffee.crema.core.LedgerEntry
import coffee.crema.core.MeasureView
import coffee.crema.core.ScaleRole
import coffee.crema.core.UsualScale
import coffee.crema.core.VesselReadout
import coffee.crema.core.VesselReadoutInput
import coffee.crema.ui.MainUiState
import coffee.crema.ui.containerViewOf
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.vesselReadout
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Containers' parts (#670, designs/containers/containers.html): the chip and line, the picker, the card and its sheet. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w400dp-h1400dp")
class ContainersTest {
    @get:Rule val compose = createComposeRule()

    private fun container(name: String, emptyG: Float, shape: ContainerShape, capacityG: Float? = null): Container =
        (addContainer(ContainerDraft(name = name, emptyG = emptyG, shape = shape, capacityG = capacityG), 1_000) as ContainerEdit.Saved).details

    private val glass = container("Example glass", 350f, ContainerShape.Glass, capacityG = 300f)
    private val cup = container("Example dosing cup", 42.6f, ContainerShape.DoseCup)
    private val ui = MainUiState(containers = containerViewOf(listOf(glass, cup)))

    // ── The readout ──

    private fun readout(c: Container? = glass, others: List<String> = emptyList(), rawG: Float, netG: Float?, measure: MeasureView? = null): VesselReadout =
        assertNotNull(
            vesselReadout(
                VesselReadoutInput(
                    scale = ScaleRole.Cup, container = c, otherNames = others, unrecognised = c == null, anySaved = true,
                    measure = measure, rawG = rawG, netG = netG, busy = false, unit = "grams",
                ),
            ),
        )

    private fun measure(total: Float?, ledger: List<LedgerEntry> = emptyList()) =
        MeasureView(scale = ScaleRole.Cup, stepG = total ?: 0f, vesselTotalG = total, ledger = ledger)

    @Test
    fun `the chip names the container, offers the other match, or asks`() {
        var taps = 0
        compose.setContent {
            CremaTheme {
                androidx.compose.foundation.layout.Column {
                    VesselChip(readout(rawG = 350f, netG = 0f), { taps++ })
                    VesselChip(readout(others = listOf("Example mug"), rawG = 350f, netG = 0f), { taps++ })
                    VesselChip(readout(c = null, rawG = 500f, netG = null), { taps++ })
                }
            }
        }
        for (chip in listOf("Example glass", "Example glass · or Example mug?", "Which container?")) compose.onNodeWithText(chip).performClick()
        assertEquals(3, taps)
    }

    @Test
    fun `over capacity warns`() {
        val over = readout(rawG = 670f, netG = 320f, measure = measure(320f))
        assertEquals(true, over.warns)
        compose.setContent { CremaTheme { VesselLine(over, onLedger = null) } }
        compose.onNodeWithText(over.line).assertExists()
    }

    @Test
    fun `an unknown total has no ledger to open`() {
        val unknown = readout(rawG = 400f, netG = 50f, measure = measure(null))
        assertNull(unknown.ledger?.total)
        compose.setContent { CremaTheme { VesselLine(unknown, onLedger = {}, lead = "target 36 g") } }
        compose.onNodeWithText("target 36 g · ${unknown.line}", substring = true).assertExists()
    }

    // ── The picker ──

    @Test
    fun `the picker has the containers for that scale, then Tare now and No container`() {
        val picks = mutableListOf<String?>()
        var tares = 0
        compose.setContent {
            CremaTheme {
                VesselPicker(ui, ScaleRole.Cup, activeId = glass.id, canTare = true, onPick = { picks += it }, onTare = { tares++ }, onEdit = {})
            }
        }
        compose.onNodeWithText("Example glass").assertIsSelected().performClick()
        compose.onAllNodesWithText("Example dosing cup").assertCountEquals(0)
        compose.onNodeWithText("No container").performClick()
        compose.onNodeWithText("Tare now").performClick()
        compose.onNodeWithText("Edit containers…").assertExists()
        assertEquals(listOf(glass.id, null), picks)
        assertEquals(1, tares)
    }

    @Test
    fun `Tare now is off while the scale can't take it`() {
        compose.setContent {
            CremaTheme { VesselPicker(ui, ScaleRole.Dose, activeId = null, canTare = false, onPick = {}, onTare = {}, onEdit = {}) }
        }
        compose.onNodeWithText("Example dosing cup").assertExists()
        compose.onNodeWithText("Tare now").assertIsNotEnabled()
    }

    // ── The card and its sheet ──

    @Test
    fun `the card lists them, and Edit opens the one`() {
        val edits = mutableListOf<Container>()
        compose.setContent { CremaTheme { ContainersCard(ui, onAdd = {}, onEdit = { edits += it }) } }
        compose.onNodeWithText("Containers · 2").assertExists()
        compose.onNodeWithContentDescription("Edit Example glass").performClick()
        assertEquals(listOf(glass), edits)
    }

    private class Saved {
        val drafts = mutableListOf<ContainerDraft>()
        var closed = 0
        var deleted = 0
    }

    private fun form(start: Container? = null, steady: Float? = null, refuse: String? = null, doseScale: String? = null): Saved {
        val saved = Saved()
        compose.setContent {
            CremaTheme {
                ContainerForm(
                    start = start, library = listOf(glass, cup), unit = "g", cupScale = "Example scale", doseScale = doseScale,
                    steadyG = { steady },
                    onSave = { saved.drafts += it; refuse },
                    onDelete = { saved.deleted++ },
                    onClose = { saved.closed++ },
                )
            }
        }
        return saved
    }

    private fun weightFieldReads(text: String) = compose.onNodeWithContentDescription("Empty weight").assert(
        SemanticsMatcher("reads $text") { it.config.getOrNull(SemanticsProperties.EditableText)?.text == text },
    )

    @Test
    fun `a steady reading is the empty weight, until it's typed over`() {
        val saved = form(steady = 226f)
        compose.onNodeWithText("226.0 g steady on Example scale. Put it on empty.").assertExists()
        weightFieldReads("226.0")
        compose.onNodeWithContentDescription("Name").performTextReplacement("Example jug")
        compose.onNodeWithText("Jug").performClick()
        compose.onNodeWithText("Save").performClick()
        saved.drafts.single().let {
            assertEquals("Example jug", it.name)
            assertEquals(226f, it.emptyG)
            assertEquals(ContainerShape.Jug, it.shape)
            assertEquals(UsualScale.Cup, it.usualScale)
        }
        assertEquals(1, saved.closed)

        compose.onNodeWithContentDescription("Empty weight").performTextReplacement("230,5")
        compose.onNodeWithText("Save").performClick()
        assertEquals(230.5f, saved.drafts.last().emptyG)
    }

    @Test
    fun `the shape picks the usual scale until one is chosen`() {
        val saved = form(steady = 60f)
        compose.onNodeWithContentDescription("Name").performTextReplacement("Example cup")
        compose.onNodeWithText("Dosing cup").performClick()
        compose.onNodeWithText("Save").performClick()
        assertEquals(UsualScale.Dose, saved.drafts.last().usualScale)
        compose.onNodeWithText("Either").performClick()
        compose.onNodeWithText("Save").performClick()
        assertEquals(UsualScale.Any, saved.drafts.last().usualScale)
    }

    @Test
    fun `a weight close to another's warns and can still be saved`() {
        val saved = form()
        compose.onNodeWithText("Example glass", substring = true).assertDoesNotExist()
        compose.onNodeWithContentDescription("Name").performTextReplacement("Example mug")
        compose.onNodeWithContentDescription("Empty weight").performTextReplacement("351")
        compose.onNodeWithText("Example glass", substring = true).assertExists()
        compose.onNodeWithText("Save").performClick()
        assertEquals(1, saved.closed)
    }

    @Test
    fun `coffee and beans are stored as the core names them`() {
        val saved = form(start = cup)
        for ((label, wire) in listOf("Coffee" to "beverage", "Beans" to "dose", "Milk" to "milk", "Water" to "water", "Nothing set" to null)) {
            compose.onNodeWithText(label).performScrollTo().performClick()
            compose.onNodeWithText("Save").performClick()
            assertEquals(wire, saved.drafts.last().usualContents)
        }
    }

    @Test
    fun `stored contents open on their own choice, and free text stays under Other`() {
        var start by mutableStateOf(cup)
        compose.setContent {
            CremaTheme {
                key(start) {
                    ContainerForm(start, listOf(glass, cup), "g", null, null, steadyG = { null }, onSave = { null }, onDelete = {}, onClose = {})
                }
            }
        }
        for ((wire, label) in listOf("beverage" to "Coffee", "dose" to "Beans", "espresso" to "Other…", "beans" to "Other…")) {
            start = cup.copy(usualContents = wire)
            compose.waitForIdle()
            compose.onNodeWithText(label).assertIsSelected()
            compose.onAllNodesWithText(wire).assertCountEquals(if (label == "Other…") 1 else 0)
        }
    }

    @Test
    @Config(qualifiers = "w320dp-h640dp")
    fun `every choice is inside a narrow phone`() {
        form(start = cup)
        val width = compose.onRoot().fetchSemanticsNode().boundsInRoot.right
        for (label in listOf("Nothing set", "Coffee", "Beans", "Milk", "Water", "Other…")) {
            val bounds = compose.onNodeWithText(label).performScrollTo().fetchSemanticsNode().boundsInRoot
            assertTrue(bounds.width > 0 && bounds.right <= width, "$label: $bounds in $width")
        }
    }

    @Test
    fun `a refusal is shown and the sheet stays`() {
        val saved = form(refuse = "Give it a name.")
        compose.onNodeWithText("Save").performClick()
        compose.onNodeWithText("Give it a name.").assertExists()
        assertEquals(0, saved.closed)
    }

    @Test
    fun `editing keeps the stored weight whatever is on the scale, and can delete`() {
        val saved = form(start = cup, steady = 350f)
        weightFieldReads("42.6")
        compose.onNodeWithText("Save").performClick()
        assertEquals(cup.emptyG, saved.drafts.single().emptyG)
        compose.onNodeWithText("Delete").performScrollTo().performClick()
        assertEquals(1, saved.deleted)
    }
}
