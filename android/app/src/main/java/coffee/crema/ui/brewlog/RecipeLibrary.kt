package coffee.crema.ui.brewlog

import coffee.crema.core.ConfirmAction
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coffee.crema.brew.formatClock
import coffee.crema.brew.methodIcon
import coffee.crema.brew.methodLabel
import coffee.crema.brew.CoreJson
import coffee.crema.brew.stepKindLabel
import coffee.crema.core.recipeEstimatedDurationJson
import coffee.crema.core.BrewRecipe
import coffee.crema.core.RecipeTimeEstimate
import coffee.crema.ui.components.CremaButton
import coffee.crema.ui.components.CremaButtonVariant
import coffee.crema.ui.components.CremaCard
import coffee.crema.ui.components.CremaConfirmDialog
import coffee.crema.ui.components.CremaOverflowMenu
import coffee.crema.ui.components.Eyebrow
import coffee.crema.ui.components.FavoriteStar
import coffee.crema.ui.components.OverflowItem
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.theme.JetBrainsMono
import kotlin.math.roundToInt

/*
 * The Brew recipes library section (issue #10) — guided plans live on the
 * Profiles screen next to the machine profiles, but as a distinct section:
 * selecting a profile uploads it to the DE1; a recipe never touches the
 * machine (the Scale screen's Brew tab picks + runs it). Shared by the
 * tablet ProfilesScreen and PhoneProfilesScreen.
 */

/**
 * The library list: the user's live recipes plus the built-ins (hidden ones
 * only when [showHidden]), method-grouped (label order), each group in the
 * core's library [order] (favorites, then last made, then by name) — honoring
 * the page search (name, method, credit). With no answer from the core:
 * built-ins in catalogue order, then the user's most-recent first.
 */
fun visibleBrewRecipes(
    recipes: List<BrewRecipe>,
    query: String,
    builtins: List<BrewRecipe> = emptyList(),
    hidden: Set<String> = emptySet(),
    showHidden: Boolean = false,
    order: List<String>? = null,
): List<BrewRecipe> {
    val q = query.trim().lowercase()
    val builtinOrder = builtins.withIndex().associate { (i, r) -> r.id to i }
    val at = order?.withIndex()?.associate { (i, id) -> id to i }.orEmpty()
    val user = recipes.filter { it.deletedAt == null && it.id !in builtinOrder }
    val shownBuiltins = builtins.filter { showHidden || it.id !in hidden }
    return (shownBuiltins + user)
        .filter {
            q.isEmpty() || it.name.lowercase().contains(q) ||
                methodLabel(it.method).lowercase().contains(q) || it.method.contains(q) ||
                it.credit.orEmpty().lowercase().contains(q)
        }
        .sortedWith(
            compareBy<BrewRecipe> { methodLabel(it.method) }
                .thenBy { at[it.id] ?: Int.MAX_VALUE }
                .thenBy { if (it.id in builtinOrder) 0 else 1 }
                .thenBy { builtinOrder[it.id] ?: 0 }
                .thenByDescending { it.updatedAt },
        )
}

/** Whether [url] is safe to hand to ACTION_VIEW — http(s) only (a backup can
 *  carry any string). */
fun isOpenableSourceUrl(url: String?): Boolean {
    val u = url?.trim()?.lowercase() ?: return false
    return u.startsWith("https://") || u.startsWith("http://")
}

/**
 * The recipe's free-text setup notes (filter, water recipe …) — small
 * secondary text styled like [RecipeCreditLine]. [maxLines] clamps it on
 * cards; the setup card shows it in full. [label] prefixes it ("Recipe
 * notes" on the guided summary). Renders nothing without notes.
 */
@Composable
fun RecipeNotesLine(
    notes: String?,
    modifier: Modifier = Modifier,
    maxLines: Int = Int.MAX_VALUE,
    label: String? = null,
    textAlign: androidx.compose.ui.text.style.TextAlign? = null,
) {
    val shown = notes?.trim()?.takeIf { it.isNotEmpty() } ?: return
    val text = androidx.compose.ui.text.buildAnnotatedString {
        if (label != null) {
            pushStyle(androidx.compose.ui.text.SpanStyle(fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold))
            append(label)
            pop()
            append("  ")
        }
        append(shown)
    }
    Text(
        text,
        style = MaterialTheme.typography.bodySmall.copy(fontSize = 11.5.sp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = maxLines,
        overflow = TextOverflow.Ellipsis,
        textAlign = textAlign,
        modifier = modifier.testTag("recipe-notes-line"),
    )
}

/**
 * The recipe's credit line — small secondary text, with a "Source" link that
 * opens [sourceUrl] externally (ACTION_VIEW). Attribution only:
 * no logos, no endorsement wording. Renders nothing without a credit.
 */
@Composable
fun RecipeCreditLine(credit: String?, sourceUrl: String?, modifier: Modifier = Modifier, maxLines: Int = 2) {
    val shown = credit?.trim()?.takeIf { it.isNotEmpty() } ?: return
    val context = LocalContext.current
    val url = sourceUrl?.takeIf { isOpenableSourceUrl(it) }
    Row(
        modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            shown,
            style = MaterialTheme.typography.bodySmall.copy(fontSize = 11.5.sp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = maxLines,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false).testTag("recipe-credit"),
        )
        if (url != null) {
            Row(
                Modifier
                    .clip(RoundedCornerShape(6.dp))
                    .clickable {
                        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url))
                            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        try {
                            context.startActivity(intent)
                        } catch (_: ActivityNotFoundException) {
                            // No browser — nothing sensible to do.
                        }
                    }
                    .padding(horizontal = 4.dp, vertical = 6.dp)
                    .semantics { contentDescription = "Open recipe source" }
                    .testTag("recipe-source"),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Text(
                    "Source",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.primary,
                )
                PhIcon("arrow-square-out", sizeDp = 12, tint = MaterialTheme.colorScheme.primary, contentDescription = null)
            }
        }
    }
}

/** A small outlined pill — "DEFAULT", "BUILT-IN". */
@Composable
fun RecipeBadge(text: String, primary: Boolean) {
    val color = if (primary) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
    Box(
        Modifier
            .border(1.dp, color, RoundedCornerShape(999.dp))
            .padding(horizontal = 8.dp, vertical = 2.dp),
    ) {
        Text(
            text,
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp, letterSpacing = 0.5.sp),
            color = color,
        )
    }
}

/** Estimated run time — the core's `BrewRecipe::estimated_duration`: the
 *  sum of every step's duration (a drawdown's expected time included, no
 *  hidden windows for untimed steps), `openEnded` when a step holds for an
 *  unknown time. Null when no step has a duration (moka): show no
 *  estimate. [core] is the FFI call, injectable for JVM unit tests. */
fun recipeEstimate(recipe: BrewRecipe, core: (String) -> String? = ::recipeEstimatedDurationJson): RecipeTimeEstimate? =
    core(CoreJson.encodeToString(BrewRecipe.serializer(), recipe))
        ?.let { CoreJson.decodeFromString(RecipeTimeEstimate.serializer(), it) }

/** The estimate as display text — "3:00", or "2:45+" when open-ended — for
 *  the card's "~…"; null = show nothing. The web's `recipeEstimateLabel`. */
fun recipeEstimateLabel(recipe: BrewRecipe, core: (String) -> String? = ::recipeEstimatedDurationJson): String? =
    recipeEstimate(recipe, core)?.let { formatClock(it.totalMs) + if (it.openEnded) "+" else "" }

/** "Bloom → Pour → Wait → Pour → Drawdown" — the card's plan line, by step
 *  kind (a built-in's long step instructions would drown it). */
fun recipeStepChain(recipe: BrewRecipe): String =
    recipe.steps.orEmpty().joinToString(" → ") { stepKindLabel(it.kind) }

@Composable
fun BrewRecipeCard(
    recipe: BrewRecipe,
    /** Whether this is what the Scale screen opens for its method. */
    isDefault: Boolean,
    onEdit: () -> Unit,
    onDuplicate: () -> Unit,
    onMakeDefault: () -> Unit,
    onDelete: () -> Unit,
    modifier: Modifier = Modifier,
    /** A bundled, read-only built-in: "Duplicate to edit" (in the menu), Hide — no Edit/Delete. */
    isBuiltin: Boolean = false,
    /** A hidden built-in (shown under "Show hidden"). */
    isHidden: Boolean = false,
    onSetHidden: (Boolean) -> Unit = {},
    /** Pick this recipe and go to Brew: the card's primary action. */
    onBrew: () -> Unit = {},
    /** Open the share sheet; null on the boot that has no recipe documents. */
    onShare: (() -> Unit)? = null,
    isFavorite: Boolean = false,
    onToggleFavorite: (() -> Unit)? = null,
    phone: Boolean = false,
) {
    RecipeCardLayout(
        // A recipe with a picked icon is never one of these: it has a DocRecipeCard.
        picked = null,
        method = recipe.method,
        eyebrow = methodLabel(recipe.method),
        badges = {
            if (isBuiltin) RecipeBadge(if (isHidden) "HIDDEN" else "BUILT-IN", primary = false)
            if (isDefault) RecipeBadge("DEFAULT", primary = true)
        },
        name = recipe.name,
        credit = { RecipeCreditLine(recipe.credit, recipe.sourceUrl) },
        brewLine = buildString {
            append("${recipe.doseG.roundToInt()} g · ${recipe.waterG.roundToInt()} g water")
            recipe.tempC?.let { append(" · ${it.roundToInt()} °C") }
            recipeEstimateLabel(recipe)?.let { append(" · ~$it") }
        },
        stepChain = recipeStepChain(recipe),
        notes = { RecipeNotesLine(recipe.notes, maxLines = 2) },
        onBrew = onBrew,
        modifier = modifier,
        menu = { askDelete ->
            buildList {
                if (isBuiltin) {
                    add(OverflowItem("copy", "Duplicate to edit", onDuplicate))
                } else {
                    add(OverflowItem("pencil-simple", "Edit", onEdit))
                    add(OverflowItem("copy", "Duplicate", onDuplicate))
                }
                if (!isDefault) add(OverflowItem("check-circle", "Make default", onMakeDefault))
                onShare?.let { add(OverflowItem("share-network", "Share…", it)) }
                when {
                    !isBuiltin -> add(OverflowItem("trash", "Delete recipe", askDelete, danger = true))
                    isHidden -> add(OverflowItem("arrow-counter-clockwise", "Unhide recipe", { onSetHidden(false) }))
                    else -> add(OverflowItem("archive", "Hide recipe", { onSetHidden(true) }))
                }
            }
        },
        onDelete = onDelete,
        isFavorite = isFavorite,
        onToggleFavorite = onToggleFavorite,
        phone = phone,
    )
}

/**
 * Every Library recipe card's one shape (#1066, web #1065): the method's
 * icon and label (left out for a recipe with no hand brew) with the badges,
 * the name, the credit, the hand brew's numbers where it has them, the
 * steps, the notes, the star top right, then Make it now and ⋯ for everything else. [menu]
 * gets the Delete confirmation's opener.
 */
@Composable
fun RecipeCardLayout(
    /** Its picked icon's name, else its method's brewer is drawn, else a cup. */
    picked: String?,
    method: String?,
    eyebrow: String?,
    name: String,
    stepChain: String,
    /** Null = it can't be made here: no Make it now. */
    onBrew: (() -> Unit)?,
    menu: (askDelete: () -> Unit) -> List<OverflowItem>,
    onDelete: () -> Unit,
    modifier: Modifier = Modifier,
    badges: @Composable () -> Unit = {},
    credit: @Composable () -> Unit = {},
    brewLine: String? = null,
    notes: @Composable () -> Unit = {},
    isFavorite: Boolean = false,
    /** Null = no star: a recipe this build can't read. */
    onToggleFavorite: (() -> Unit)? = null,
    phone: Boolean = false,
) {
    var confirmDelete by remember { mutableStateOf(false) }
    CremaCard(modifier = modifier.fillMaxWidth(), shape = RoundedCornerShape(14.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                coffee.crema.ui.recipes.RecipeIcon(picked, method, sizeDp = 40)
                Column(Modifier.weight(1f)) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.weight(1f)) { eyebrow?.let { Eyebrow(it) } }
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) { badges() }
                    }
                    Text(
                        name.ifBlank { "Untitled recipe" },
                        style = MaterialTheme.typography.titleLarge,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                onToggleFavorite?.let {
                    FavoriteStar(isFavorite, name.ifBlank { "Untitled recipe" }, it, Modifier.align(Alignment.Top), phone)
                }
            }
            credit()
            brewLine?.let {
                Text(
                    it,
                    style = TextStyle(fontFamily = JetBrainsMono, fontSize = 11.5.sp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (stepChain.isNotBlank()) {
                Text(
                    stepChain,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            notes()
            Row(
                Modifier.padding(top = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                // Make it now is the card's one primary action, built-ins
                // included; everything else is in ⋯.
                if (onBrew == null) Spacer(Modifier.weight(1f)) else CremaButton(
                    onClick = onBrew,
                    modifier = Modifier.weight(1f).testTag("recipe-brew"),
                    icon = methodIcon(method),
                    label = "Make it now",
                )
                Box(Modifier.testTag("recipe-menu")) { CremaOverflowMenu(items = menu { confirmDelete = true }) }
            }
        }
    }
    if (confirmDelete) {
        val text = coffee.crema.ui.confirmText(coffee.crema.core.ConfirmQuestion.DeleteRecipe(name))
        CremaConfirmDialog(
            title = text.title,
            body = text.body,
            confirmLabel = text.confirmLabel,
            action = ConfirmAction.DeleteRecipe,
            onConfirm = { onDelete(); confirmDelete = false },
            onDismiss = { confirmDelete = false },
        )
    }
}

/**
 * Brew's phone dropdown recipes, most recent first (brew-modes owner
 * revision): the selected recipe, then each method's last-used recipe (the
 * library pointers a pick or a brew moves), then the rest of the library in
 * its own order. Hidden built-ins and deleted recipes are left out.
 */
fun recentBrewRecipes(ui: coffee.crema.ui.MainUiState, selectedId: String?): List<BrewRecipe> {
    val all = visibleBrewRecipes(ui.brewRecipes, "", ui.builtinRecipes, ui.hiddenBuiltinRecipes, order = ui.brewLibrary.libraryOrder)
    val byId = all.associateBy { it.id }
    val lead = (listOfNotNull(selectedId) + ui.lastRecipeByMethod.values).distinct().mapNotNull { byId[it] }
    return lead + all.filter { it !in lead }
}
