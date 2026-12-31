package coffee.crema.ui.components

import androidx.compose.foundation.layout.size
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

/**
 * The star of a profile, bean or recipe card, and of a bean's and a profile's
 * own screen (X108): filled for a favorite, outlined for the rest; a tap adds
 * [name] or takes it out. Web's `FavoriteStar`.
 */
@Composable
fun FavoriteStar(
    on: Boolean,
    name: String,
    onToggle: () -> Unit,
    modifier: Modifier = Modifier,
    /** The phone's cards draw it a little larger. */
    phone: Boolean = false,
    sizeDp: Int = if (phone) 34 else 32,
    iconDp: Int = if (phone) 20 else 18,
) {
    IconButton(onClick = onToggle, modifier = modifier.size(sizeDp.dp)) {
        PhIcon(
            if (on) "star-fill" else "star",
            sizeDp = iconDp,
            tint = if (on) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            contentDescription = if (on) "Remove $name from favorites" else "Add $name to favorites",
        )
    }
}
