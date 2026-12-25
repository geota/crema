package coffee.crema.ui.recipes

import android.app.Application
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.ViewModelStore
import coffee.crema.core.RecipeEditOp
import coffee.crema.core.RecipeEditOpAddStepInner
import coffee.crema.core.ShotProfile
import coffee.crema.core.StepDetail
import coffee.crema.core.StepKindName
import coffee.crema.profiles.CremaProfile
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.VmHarness
import coffee.crema.ui.theme.CremaTheme
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The recipe Shot step's profile chooser: what it shows comes from the core
 * (`profile_chooser_view`), and a Shot step's Profile opens it in the step
 * sheet. One test per behaviour, through the real core. Invented profiles.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w411dp-h891dp")
class ProfileChooserTest {
    @get:Rule val compose = createComposeRule()

    private val store = ViewModelStore()

    @After
    fun tearDown() {
        VmHarness.end(store)
    }

    private fun profile(id: String, name: String, pinned: Boolean = false, beverage: String? = null) =
        CremaProfile(id = id, name = name, author = "Example Roaster", pinned = pinned, beverageType = beverage)

    /** Four used lately, one pour over, one pinned. */
    private val library = listOf(
        profile("p-amber", "Amber Ridge"),
        profile("p-bloom", "Bloom Garden"),
        profile("p-cedar", "Cedar Lever"),
        profile("p-dune", "Dune Turbo"),
        profile("p-ember", "Ember Lever"),
        profile("p-fjord", "Fjord Filter", beverage = "pourover"),
        profile("p-grove", "Grove Classic", pinned = true),
    )
    private val lastUsed = mapOf("p-dune" to 400L, "p-bloom" to 300L, "p-amber" to 200L, "p-cedar" to 100L, "p-ember" to 50L)

    private var chosen: CremaProfile? = null

    private fun chooser(selectedId: String? = "p-fjord", wide: Boolean = false) {
        compose.setContent {
            CremaTheme {
                ProfileChooser(library, emptySet(), lastUsed, selectedId, wide, onChoose = { chosen = it })
            }
        }
        compose.waitForIdle()
    }

    private fun names(): List<String> = compose.onAllNodesWithTag("profile-chooser-row", useUnmergedTree = false)
        .fetchSemanticsNodes()
        .map { node -> library.first { p -> node.config.getOrElseNullable(SemanticsProperties.Text) { null }.orEmpty().any { it.text == p.name } }.name }

    @Test
    fun `it opens on Used lately, then the step's and pinned first, then A to Z`() {
        chooser()
        assertEquals(
            listOf("Dune Turbo", "Bloom Garden", "Amber Ridge", "Cedar Lever", "Fjord Filter", "Grove Classic", "Ember Lever"),
            names(),
        )
    }

    @Test
    fun `a search narrows the rows`() {
        chooser()
        compose.onNode(hasSetTextActionUnder("profile-chooser-search")).performTextInput("lever")
        compose.waitForIdle()
        assertEquals(listOf("Cedar Lever", "Ember Lever"), names())
    }

    @Test
    fun `a chip filters the rows`() {
        chooser()
        compose.onNodeWithTag("profile-chooser-chip-b:pourover").performClick()
        compose.waitForIdle()
        assertEquals(listOf("Fjord Filter"), names())
        compose.onNodeWithTag("profile-chooser-chip-pinned").performClick()
        compose.waitForIdle()
        assertEquals(listOf("Grove Classic"), names())
        // On a phone a tap chooses.
        compose.onNode(hasTestTag("profile-chooser-row") and hasText("Grove Classic")).performClick()
        assertEquals("p-grove", chosen?.id)
    }

    @Test
    fun `the step's profile is ticked, and only that one`() {
        chooser(selectedId = "p-bloom")
        val ticked = compose.onAllNodes(hasTestTag("profile-chooser-row") and SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))
        ticked.assertCountEquals(1)
        assertTrue(ticked.fetchSemanticsNodes().single().config[SemanticsProperties.Text].any { it.text == "Bloom Garden" })
    }

    @Test
    @Config(qualifiers = "w1280dp-h800dp-land")
    fun `on a wide screen a tap previews and Use this profile chooses`() {
        chooser(wide = true)
        compose.onNode(hasTestTag("profile-chooser-row") and hasText("Dune Turbo")).performClick()
        compose.waitForIdle()
        assertEquals(null, chosen, "a tap only previews")
        compose.onNode(hasText("Dune Turbo") and hasAnyAncestor(hasTestTag("profile-chooser-preview")), useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("profile-chooser-use").performClick()
        assertEquals("p-dune", chosen?.id)
    }

    // ── In the step sheet, over a real VM and the real core ──────────────

    private fun vm(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.appStart(vm)
        return vm
    }

    /** A draft with one Shot step on the first profile; [id] replaces its id when given. */
    private fun shotDraft(vm: MainViewModel, id: String? = null) {
        val first = VmHarness.ownState(vm).profiles.first()
        assertTrue(vm.newRecipeDoc(RecipeDocOwner.PROFILES))
        assertTrue(vm.recipeDocEdits.apply(RecipeEditOp.AddStep(RecipeEditOpAddStepInner(kind = StepKindName.Shot, profile = ShotProfile(first.id, first.name, false)))))
        if (id != null) {
            val doc = vm.recipeDocEdit.value!!.doc.jsonObject
            assertTrue(vm.recipeDocEdits.openUnsaved(RecipeDocOwner.PROFILES, JsonObject(doc + ("id" to JsonPrimitive(id))).toString()))
        }
    }

    // The VM-backed tests run at tablet size, as the editor's own screen test does.
    @Test
    @Config(qualifiers = "w1280dp-h800dp-land")
    fun `choosing in the step sheet sets the step's profile`() {
        val vm = vm()
        shotDraft(vm)
        val other = VmHarness.ownState(vm).profiles.first { it.id != VmHarness.ownState(vm).profiles.first().id && it.id !in VmHarness.ownState(vm).hiddenProfileIds }
        compose.setContent {
            CremaTheme {
                val draft by vm.recipeDocEdit.collectAsState()
                draft?.let { d -> StepSheet(vm, d.view, d.view.steps.first(), onClose = {}) }
            }
        }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-doc-step-profile").performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("profile-chooser").assertExists()
        compose.onNode(hasSetTextActionUnder("profile-chooser-search")).performTextInput(other.name)
        compose.waitForIdle()
        compose.onAllNodes(hasTestTag("profile-chooser-row") and hasText(other.name))[0].performClick()
        compose.onNodeWithTag("profile-chooser-use").performClick()
        compose.waitForIdle()
        val shot = vm.recipeDocEdit.value!!.view.steps.first().detail as StepDetail.Shot
        assertEquals(other.id, shot.content.profileId)
        compose.onAllNodesWithTag("profile-chooser").assertCountEquals(0)
    }

    @Test
    @Config(qualifiers = "w1280dp-h800dp-land")
    fun `a read-only recipe's Profile can't open the chooser`() {
        val vm = vm()
        shotDraft(vm, id = "builtin:hoffmann-moka")
        val draft = vm.recipeDocEdit.value!!
        assertTrue(draft.view.readOnly)
        compose.setContent { CremaTheme { StepSheet(vm, draft.view, draft.view.steps.first(), onClose = {}) } }
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-doc-step-profile").assertIsNotEnabled().performClick()
        compose.waitForIdle()
        compose.onAllNodesWithTag("profile-chooser").assertCountEquals(0)
    }
}

/** The text field inside the node tagged [tag]. */
private fun hasSetTextActionUnder(tag: String): SemanticsMatcher =
    androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasAnyAncestor(hasTestTag(tag))
