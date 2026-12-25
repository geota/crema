package coffee.crema.ui.recipes

import android.app.Application
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import coffee.crema.brew.CustomMethods
import coffee.crema.core.BrewMethodStyle
import coffee.crema.core.CustomBrewMethod
import coffee.crema.ui.DocRecipe
import coffee.crema.ui.theme.CremaTheme
import kotlin.test.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The recipe icon's painter. Which drawing a recipe gets is the core's (`recipe_icon.json`'s vectors). */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class RecipeIconTest {
    @get:Rule val compose = createComposeRule()

    private fun names(): List<String> =
        compose.onAllNodes(SemanticsMatcher.keyIsDefined(RecipeIconName), useUnmergedTree = true)
            .fetchSemanticsNodes().map { it.config[RecipeIconName] }

    @Test
    fun `the picked icon, else the brewer, else a cup, in both themes`() {
        val dark = mutableStateOf(true)
        compose.setContent {
            CremaTheme(darkTheme = dark.value, forceDark = false) {
                Column {
                    RecipeIcon("tea", "pourover", 40)
                    RecipeIcon(null, "pourover", 32)
                    RecipeIcon(null, null, 30)
                    RecipeIcon("teapot-9000", "chemex", 28)
                }
            }
        }
        assertEquals(listOf("tea", "v60", "plain", "plain"), names())
        dark.value = false
        compose.waitForIdle()
        assertEquals(listOf("tea", "v60", "plain", "plain"), names())
    }

    @Test
    fun `every drawing's paths parse`() {
        // The app's path parser reads each of them; a bad path would throw.
        val all = listOf(
            "plain", "espresso", "americano", "longblack", "whiteam", "cortado", "flatwhite", "cappuccino", "latte", "iced",
            "tea", "hotchoc", "babyccino", "demi", "cup", "mug", "mugwater", "rocks", "gib", "tall", "togo", "art", "jug",
            "bean", "drop", "steam", "leaf", "cold", "moon", "sun", "star", "heart", "v60", "aeropress", "frenchpress",
            "chemex", "kalita", "clever", "moka", "siphon", "coldbrew",
        )
        compose.setContent { CremaTheme { Column { all.forEach { RecipeIcon(it, null, 22) } } } }
        assertEquals(all, names())
    }

    @Test
    fun `a custom method's icon follows the one it was given`() {
        val id = "custom:00000000-0000-4000-8000-000000000001"
        fun orb(icon: String) = CustomBrewMethod(id, "Example method", BrewMethodStyle.Percolation, icon, createdAt = 1, updatedAt = 1)
        try {
            CustomMethods.all = listOf(orb("flask"))
            compose.setContent { CremaTheme { RecipeIcon(null, id, 32) } }
            assertEquals(listOf("siphon"), names())
            CustomMethods.all = listOf(orb("snowflake"))
            compose.waitForIdle()
            assertEquals(listOf("coldbrew"), names())
        } finally {
            CustomMethods.all = emptyList()
        }
    }

    @Test
    fun `a card wears its recipe's icon`() {
        compose.setContent {
            CremaTheme { DocRecipeCard(DocRecipe("recipe:x", "Example brew", "aeropress")) {} }
        }
        compose.onAllNodesWithText("Example brew").assertCountEquals(1)
        assertEquals(listOf("aeropress"), names())
    }
}
