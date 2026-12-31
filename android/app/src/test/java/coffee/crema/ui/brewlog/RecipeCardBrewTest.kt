package coffee.crema.ui.brewlog

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import coffee.crema.ui.theme.CremaTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import kotlin.test.assertEquals

/**
 * The Library's recipe card (#1060): Make it now is its primary action on every
 * recipe, built-ins included, and a machine or tea recipe's too (#1066);
 * Duplicate to edit is in the menu, not on the card.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class RecipeCardBrewTest {
    @get:Rule val compose = createComposeRule()

    private val handBrew = coffee.crema.core.BrewRecipe(
        id = "recipe:example", name = "Example pour-over", method = "pourover", doseG = 15f, waterG = 250f,
        steps = emptyList(), createdAt = 1, updatedAt = 1,
    )

    private fun card(builtin: Boolean, onBrew: () -> Unit, onEdit: () -> Unit = {}) {
        val recipe = handBrew
        compose.setContent {
            CremaTheme {
                BrewRecipeCard(
                    recipe = recipe,
                    isDefault = false,
                    onEdit = onEdit,
                    onDuplicate = {},
                    onMakeDefault = {},
                    onDelete = {},
                    isBuiltin = builtin,
                    onBrew = onBrew,
                )
            }
        }
    }

    @Test fun `a built-in's card brews, and Duplicate to edit is in its menu`() {
        var brewed = 0
        card(builtin = true, onBrew = { brewed++ })
        compose.onAllNodesWithText("Duplicate to edit").assertCountEquals(0)
        compose.onNodeWithTag("recipe-brew").performClick()
        assertEquals(1, brewed)
        compose.onNodeWithTag("recipe-menu").performClick()
        compose.onNodeWithText("Duplicate to edit").assertExists()
        compose.onNodeWithText("Edit").assertDoesNotExist()
        compose.onNodeWithText("Delete recipe").assertDoesNotExist()
        compose.onNodeWithText("Hide recipe").assertExists()
    }

    @Test fun `your own recipe's card brews, and Edit, Duplicate, Make default and Delete are in its menu`() {
        var brewed = 0
        var edited = 0
        card(builtin = false, onBrew = { brewed++ }, onEdit = { edited++ })
        compose.onNodeWithTag("recipe-brew").performClick()
        compose.onNodeWithTag("recipe-menu").performClick()
        listOf("Duplicate", "Make default", "Delete recipe").forEach { compose.onNodeWithText(it).assertExists() }
        compose.onNodeWithText("Edit").performClick()
        assertEquals(1, brewed)
        assertEquals(1, edited)
    }

    /** X108: the profile and bean cards' star, on every recipe a person can make. */
    @Test fun `the star adds the recipe to the favorites and takes it out`() {
        var on by mutableStateOf(false)
        compose.setContent {
            CremaTheme {
                BrewRecipeCard(handBrew, false, {}, {}, {}, {}, isBuiltin = true, isFavorite = on, onToggleFavorite = { on = !on })
            }
        }
        compose.onNodeWithContentDescription("Add ${handBrew.name} to favorites").performClick()
        assertEquals(true, on)
        compose.onNodeWithContentDescription("Remove ${handBrew.name} from favorites").performClick()
        assertEquals(false, on)
    }

    /** #862: built-ins too. The boot without recipe documents has nothing to share. */
    @Test fun `Share is in a built-in's menu, only where there is a document to share`() {
        var shared = 0
        var onShare by mutableStateOf<(() -> Unit)?>(null)
        compose.setContent {
            CremaTheme {
                BrewRecipeCard(handBrew, false, {}, {}, {}, {}, isBuiltin = true, onShare = onShare)
            }
        }
        compose.onNodeWithTag("recipe-menu").performClick()
        compose.onNodeWithText("Share…").assertDoesNotExist()
        onShare = { shared++ }
        compose.onNodeWithText("Share…").performClick()
        assertEquals(1, shared)
    }

    @Test fun `a machine recipe's card has the same shape, its steps for a line and no method label`() {
        var brewed = 0
        var opened = 0
        var duplicated = 0
        var shared = 0
        compose.setContent {
            CremaTheme {
                coffee.crema.ui.recipes.DocRecipeCard(
                    coffee.crema.ui.DocRecipe("recipe:example", "Example shot", null, stepLabels = listOf("Shot", "Hot water")),
                    onBrew = { brewed++ },
                    onDuplicate = { duplicated++ },
                    onShare = { shared++ },
                ) { opened++ }
            }
        }
        compose.onNodeWithText("Shot → Hot water").assertExists()
        compose.onNodeWithText("Steps").assertDoesNotExist()
        // The spec's and web's words (recipes-unified §3).
        compose.onNodeWithText("Make it now", useUnmergedTree = true).assertExists()
        compose.onNodeWithTag("recipe-brew").performClick()
        compose.onNodeWithTag("recipe-menu").performClick()
        compose.onNodeWithText("Delete recipe").assertExists()
        compose.onNodeWithText("Edit").performClick()
        compose.onNodeWithTag("recipe-menu").performClick()
        compose.onNodeWithText("Duplicate").performClick()
        assertEquals(1, brewed)
        assertEquals(1, opened)
        compose.onNodeWithTag("recipe-menu").performClick()
        compose.onNodeWithText("Share…").performClick()
        assertEquals(1, duplicated)
        assertEquals(1, shared)
    }
}
