package coffee.crema.ui.recipes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coffee.crema.profiles.CremaProfile
import coffee.crema.profiles.profileChooserView
import coffee.crema.profiles.subline
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaFilterChip
import coffee.crema.ui.components.CremaSearchPill
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.fmt
import coffee.crema.ui.screens.CanvasProfilePreview

/*
 * The recipe Shot step's profile chooser, drawn inside the step sheet in place
 * of its fields (the owner's option A; web's ProfileChooser.svelte). A search,
 * one row of chips (All, Used lately, Pinned, then the library's facets), then
 * "Used lately" and every other profile A to Z, each with its curve; the
 * step's profile is ticked. What shows and in what order is the core's
 * (`profile_chooser_view`): this only draws it.
 *
 * On a phone a tap chooses. On a wide screen a tap highlights a row and the
 * preview beside the list shows its curve and numbers; Use this profile
 * chooses.
 */

@Composable
internal fun ProfileChooser(
    profiles: List<CremaProfile>,
    hiddenIds: Set<String>,
    lastUsed: Map<String, Long>,
    selectedId: String?,
    wide: Boolean,
    onChoose: (CremaProfile) -> Unit,
    modifier: Modifier = Modifier,
) {
    var text by rememberSaveable { mutableStateOf("") }
    var chip by rememberSaveable { mutableStateOf<String?>(null) }
    var highlighted by rememberSaveable { mutableStateOf<String?>(null) }
    // A new chip or search starts at the top, so Used lately is never left scrolled away.
    val listState = rememberLazyListState()
    LaunchedEffect(chip, text) { listState.scrollToItem(0) }
    val view = remember(profiles, hiddenIds, lastUsed, chip, text, selectedId) {
        profileChooserView(profiles, hiddenIds, lastUsed, chip, text, selectedId)
    }
    val byId = remember(profiles) { profiles.associateBy { it.id } }
    val recent = view.recentIds.mapNotNull { byId[it] }
    val rest = view.ids.mapNotNull { byId[it] }
    val rows = recent + rest
    val previewed = highlighted?.let { byId[it] } ?: rows.firstOrNull { it.id == selectedId } ?: rows.firstOrNull()
    val searching = text.isNotBlank()
    val restLabel = when {
        recent.isNotEmpty() -> "All profiles"
        searching -> if (rest.size == 1) "1 match" else "${rest.size} matches"
        else -> if (rest.size == 1) "1 profile" else "${rest.size} profiles"
    }

    fun pick(p: CremaProfile) {
        if (wide) highlighted = p.id else onChoose(p)
    }

    val list: @Composable (Modifier) -> Unit = { m ->
        Column(m) {
            CremaSearchPill(
                query = text,
                onQueryChange = { text = it },
                placeholder = "Search profiles, authors, notes",
                modifier = Modifier.fillMaxWidth().testTag("profile-chooser-search"),
            )
            if (view.chips.isNotEmpty()) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    view.chips.forEach { c ->
                        CremaFilterChip(
                            label = c.label,
                            selected = c.selected,
                            count = c.count.toInt(),
                            modifier = Modifier.testTag("profile-chooser-chip-${c.id}"),
                            onClick = {
                                chip = if (c.id == "all") null else c.id
                                highlighted = null
                            },
                        )
                    }
                }
            }
            LazyColumn(Modifier.fillMaxWidth().weight(1f).testTag("profile-chooser-list"), state = listState) {
                if (recent.isNotEmpty()) {
                    item(key = "h-recent") { SectionHead("Used lately") }
                    items(recent, key = { "r-" + it.id }) { p ->
                        ChooserRow(p, p.id == selectedId, wide && previewed?.id == p.id) { pick(p) }
                    }
                }
                if (rest.isNotEmpty()) {
                    item(key = "h-rest") { SectionHead(restLabel, if (recent.isNotEmpty()) "A–Z" else null) }
                    items(rest, key = { "a-" + it.id }) { p ->
                        ChooserRow(p, p.id == selectedId, wide && previewed?.id == p.id) { pick(p) }
                    }
                } else if (recent.isEmpty()) {
                    item(key = "empty") {
                        Text(
                            if (searching) "No profile matches “${text.trim()}”." else "No profiles here.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(vertical = 18.dp, horizontal = 4.dp),
                        )
                    }
                }
            }
        }
    }

    if (wide && previewed != null) {
        Row(modifier.testTag("profile-chooser"), horizontalArrangement = Arrangement.spacedBy(18.dp)) {
            list(Modifier.weight(1f).fillMaxHeight())
            ChooserPreview(previewed, previewed.id == selectedId, Modifier.width(320.dp).fillMaxHeight()) { onChoose(previewed) }
        }
    } else {
        Box(modifier.testTag("profile-chooser")) { list(Modifier.fillMaxSize()) }
    }
}

@Composable
private fun SectionHead(label: String, trailing: String? = null) {
    Row(Modifier.fillMaxWidth().padding(start = 2.dp, end = 2.dp, top = 12.dp, bottom = 4.dp)) {
        Text(
            label.uppercase(),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        if (trailing != null) {
            Text(trailing, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun ChooserRow(p: CremaProfile, ticked: Boolean, highlighted: Boolean, onClick: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(if (highlighted) MaterialTheme.colorScheme.onSurface.copy(alpha = 0.07f) else MaterialTheme.colorScheme.surface.copy(alpha = 0f))
            .clickable(onClick = onClick)
            .semantics { selected = ticked }
            .testTag("profile-chooser-row")
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        CanvasProfilePreview(p.segments, Modifier.size(width = 64.dp, height = 32.dp), compact = true)
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (p.pinned) {
                    PhIcon("star-fill", sizeDp = 13, tint = MaterialTheme.colorScheme.primary, contentDescription = "Favorite")
                    Spacer(Modifier.width(5.dp))
                }
                Text(p.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            Text(
                p.subline,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (ticked) PhIcon("check", sizeDp = 18, tint = MaterialTheme.colorScheme.primary, contentDescription = "In this step")
    }
}

@Composable
private fun ChooserPreview(p: CremaProfile, current: Boolean, modifier: Modifier, onUse: () -> Unit) {
    Column(
        modifier
            .clip(RoundedCornerShape(16.dp))
            .background(MaterialTheme.colorScheme.onSurface.copy(alpha = 0.05f))
            .padding(16.dp)
            .testTag("profile-chooser-preview"),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(p.subline, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(p.name, style = MaterialTheme.typography.titleLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Box(
            Modifier.fillMaxWidth().height(150.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerLowest),
        ) {
            CanvasProfilePreview(p.segments, Modifier.fillMaxSize())
        }
        Row(Modifier.fillMaxWidth()) {
            Fact("Pre-infusion", "${p.preinfuseSeconds} s", Modifier.weight(1f))
            Fact("Temperature", "${fmt("%.1f", p.brewTemp)} °C", Modifier.weight(1f))
        }
        Row(Modifier.fillMaxWidth()) {
            Fact("Dose", "${fmt("%.1f", p.dose)} g", Modifier.weight(1f))
            Fact("Yield", "${fmt("%.1f", p.yieldOut)} g", Modifier.weight(1f))
        }
        Spacer(Modifier.weight(1f))
        CremaButton(
            onClick = onUse,
            label = if (current) "Keep this profile" else "Use this profile",
            modifier = Modifier.fillMaxWidth().testTag("profile-chooser-use"),
        )
    }
}

@Composable
private fun Fact(label: String, value: String, modifier: Modifier) {
    Column(modifier) {
        Text(label.uppercase(), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.titleMedium)
    }
}
