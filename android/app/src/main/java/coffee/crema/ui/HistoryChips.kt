package coffee.crema.ui

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import coffee.crema.core.HistoryChip
import coffee.crema.ui.components.CremaSegmentedButton
import coffee.crema.ui.components.SegOption

/*
 * History's three chips, All · Shots · Recipes (recipes-unified §4.6, Q5):
 * Shots are DE1 shot rows, in a recipe or not; Recipes are rows made in a
 * recipe, old guided brews included. Unguided hand-brew logs are under All
 * (and the method filter). The index applies the chip; the in-memory path
 * applies it the same way ([coffee.crema.history.inHistoryChip]).
 */

private val CHIP_OPTIONS = listOf(
    SegOption(HistoryChip.ALL.name, "All"),
    SegOption(HistoryChip.SHOTS.name, "Shots"),
    SegOption(HistoryChip.RECIPES.name, "Recipes"),
)

/**
 * The "All" pill's count under [chip]: every row with the chip on All, else
 * only the rows the chip keeps, so the two "All"s never disagree.
 */
@Composable
internal fun rememberChipTotal(vm: MainViewModel, chip: HistoryChip, total: Int, version: Any): Int {
    return if (chip == HistoryChip.ALL) total else androidx.compose.runtime.remember(version, chip, total) {
        vm.historyRows().count { coffee.crema.history.inHistoryChip(it, chip) }
    }
}

/** The chip as the list memory keeps it (a name), and back. */
internal fun historyChipOf(saved: String): HistoryChip = HistoryChip.entries.firstOrNull { it.name == saved } ?: HistoryChip.ALL

@Composable
internal fun HistoryChips(chip: HistoryChip, onChange: (HistoryChip) -> Unit, modifier: Modifier = Modifier) {
    CremaSegmentedButton(
        options = CHIP_OPTIONS,
        value = chip.name,
        onChange = { onChange(historyChipOf(it)) },
        modifier = modifier.testTag("history-chips"),
        compact = true,
    )
}
