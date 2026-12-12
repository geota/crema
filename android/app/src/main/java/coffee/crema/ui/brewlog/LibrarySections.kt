package coffee.crema.ui.brewlog

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import coffee.crema.ui.NavRestore
import coffee.crema.ui.components.CremaFilterChip
import coffee.crema.ui.components.PhIcon

/** The Library's sections (recipes-unified §1.3, §5.1), as its `filter` argument names them. */
internal enum class LibrarySection(val id: String, val label: String) {
    All("all", "All"),
    Recipes(NavRestore.FILTER_RECIPES, "Recipes"),
    Profiles(NavRestore.FILTER_PROFILES, "Profiles"),
    ;

    val showsRecipes: Boolean get() = this != Profiles
    val showsProfiles: Boolean get() = this != Recipes

    companion object {
        /** The section the Library's nav argument opens on. */
        fun of(filter: String?): LibrarySection = when {
            NavRestore.recipesOnly(filter) -> Recipes
            NavRestore.profilesOnly(filter) -> Profiles
            else -> All
        }
    }
}

/** All · Recipes · Profiles: each chip opens the Library on its section. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LibrarySectionChips(section: LibrarySection, onNav: (String) -> Unit, modifier: Modifier = Modifier) {
    FlowRow(modifier.testTag("library-sections"), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        LibrarySection.entries.forEach { s ->
            CremaFilterChip(
                label = s.label,
                selected = s == section,
                modifier = Modifier.testTag("library-section-${s.id}"),
                onClick = { if (s != section) onNav(NavRestore.librarySectionRoute(s.id)) },
            )
        }
    }
}

/**
 * The one-time notice after the guided brews move into the unified library
 * (recipes-unified §5.1, §5.2, §8): "Your 3 guided brews are recipes now",
 * with What changed ›. At the top of the Library's Recipes section and of
 * both pickers' Recipes sections; one dismissal hides every copy. Nothing
 * when [count] is null.
 */
@Composable
internal fun RecipeMigrationNotice(
    count: Int?,
    onDismiss: () -> Unit,
    /** The recipe boot: the runner's changes are listed too. */
    recipeBoot: Boolean,
    modifier: Modifier = Modifier,
) {
    if (count == null) return
    var open by rememberSaveable { mutableStateOf(false) }
    Column(
        modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.06f), RoundedCornerShape(12.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp)
            .testTag("recipe-migration-notice"),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(
                if (count == 1) "Your guided brew is a recipe now" else "Your $count guided brews are recipes now",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
                modifier = Modifier.weight(1f),
            )
            Text(
                "What changed ›",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.clickable(role = Role.Button) { open = !open },
            )
            PhIcon(
                "x",
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                sizeDp = 18,
                contentDescription = "Dismiss",
                modifier = Modifier.clickable(role = Role.Button, onClick = onDismiss).testTag("recipe-migration-dismiss"),
            )
        }
        if (open) {
            val lines = buildList {
                add("The Profiles page is now the Library, with your recipes first.")
                add("\"Manual recipes\" in Brew's picker is now the Recipes section, at the top.")
                add("Every recipe, its numbers and its default come with it; nothing was removed.")
                if (recipeBoot) {
                    add("An armed brew no longer locks the picker; a running one still does.")
                    add("Done records the brew and arms the next cup.")
                }
            }
            Column(Modifier.padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                lines.forEach { line ->
                    Text(
                        "• $line",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}
