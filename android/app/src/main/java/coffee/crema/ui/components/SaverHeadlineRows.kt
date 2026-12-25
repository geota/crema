package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import coffee.crema.core.saverFeedsMax
import coffee.crema.core.saverWikipediaKey
import coffee.crema.saver.SaverController
import coffee.crema.saver.SaverFeedCheck
import coffee.crema.saver.SaverLibraryUi
import coffee.crema.saver.saverFeedCount
import coffee.crema.saver.saverFeedRow
import coffee.crema.saver.saverRecentHeadlines
import coffee.crema.ui.openInBrowser
import coffee.crema.ui.theme.Newsreader
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Headlines on the screensaver (#830, D5): Wikipedia, and the feeds the person adds. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SaverHeadlineRows(controller: SaverController, library: SaverLibraryUi, enabled: Boolean) {
    val p = library.prefs
    var adding by remember { mutableStateOf(false) }
    var recent by remember { mutableStateOf(false) }
    CremaSettingsRow("Headlines", "Off by default. They sit under the other rows with their source, and change every 20 s. They aren’t links.") {
        CremaSwitch(p.headlinesOn, { on -> controller.update { it.copy(headlinesOn = on) } }, modifier = Modifier.semantics { contentDescription = "Headlines" }, enabled = enabled)
    }
    if (!p.headlinesOn) return
    /** A feed's state; nothing before its first read. */
    fun state(key: String) = saverFeedRow(library.headlines[key], library.feedProblems[key], System.currentTimeMillis()).takeIf { key in library.headlines || key in library.feedProblems }
    CremaSettingsRow("Wikipedia · In the news", listOfNotNull("Built in · Wikimedia’s free feed · CC BY-SA", state(saverWikipediaKey())).joinToString(" · ")) {
        CremaSwitch(p.wikipediaOn, { on -> controller.update { it.copy(wikipediaOn = on) } }, modifier = Modifier.semantics { contentDescription = "Wikipedia" }, enabled = enabled)
    }
    for (feed in p.feeds) CremaSettingsRow(feed.name, listOfNotNull(feed.host.takeIf { it != feed.name }, state(feed.key)).joinToString(" · ")) {
        CremaButton(onClick = { controller.removeFeed(feed.key) }, label = "Remove", enabled = enabled, variant = CremaButtonVariant.Text,
            modifier = Modifier.semantics { contentDescription = "Remove ${feed.name}" })
    }
    val max = saverFeedsMax().toInt()
    CremaSettingsRow("Your feeds", "Feeds you add are read directly by this device, on your terms with the publisher. Up to $max; no images or articles.") {
        CremaButton(onClick = { adding = true }, label = "Add a feed", enabled = enabled && p.feeds.size < max, variant = CremaButtonVariant.Outlined)
    }
    CremaSettingsRow("How many at a time", "Fewer show when the screen is too short.", stacked = true) {
        CremaSegmentedButton((1..3).map { SegOption("$it", "$it") }, "${p.headlinesAtOnce}",
            { n -> controller.update { it.copy(headlinesAtOnce = n.toInt()) } }, fillWidth = true, enabled = enabled)
    }
    CremaSettingsRow("Recent headlines", "The last 20, with links, to read in your browser.") {
        CremaButton(onClick = { recent = true }, label = "Show", variant = CremaButtonVariant.Outlined,
            modifier = Modifier.semantics { contentDescription = "Show recent headlines" })
    }
    if (recent) ModalBottomSheet(onDismissRequest = { recent = false }, containerColor = MaterialTheme.colorScheme.surfaceContainerHigh) {
        RecentHeadlines(library)
    }
    if (adding) {
        val close = { adding = false }
        AlertDialog(onDismissRequest = close, title = { Text("Add a feed") }, text = { AddFeedForm(controller, enabled, close) },
            confirmButton = { CremaButton(onClick = close, label = "Cancel", variant = CremaButtonVariant.Text) })
    }
}

/** The headlines read last. A tap opens a headline's page in the browser; Crema never reads the page. */
@Composable
internal fun RecentHeadlines(library: SaverLibraryUi) {
    val context = LocalContext.current
    val readings = library.shownReadings()
    val headlines = remember(readings) { saverRecentHeadlines(readings, System.currentTimeMillis()) }
    var noBrowser by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(start = 20.dp, end = 20.dp, bottom = 20.dp)) {
        Text("Recent headlines", style = MaterialTheme.typography.titleLarge)
        Text(
            if (noBrowser) "This device has no browser to open that in."
            else if (headlines.isEmpty()) "Nothing read yet. Headlines are read while the screensaver is showing."
            else "Tap one to open its page in your browser.",
            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = 4.dp, bottom = 8.dp),
        )
        for (headline in headlines) {
            val link = headline.link
            val open = if (link == null) Modifier
                else Modifier.clickable(onClickLabel = "Open in the browser", role = Role.Button) { noBrowser = !openInBrowser(context, link) }
            HorizontalDivider()
            Row(open.fillMaxWidth().heightIn(min = 56.dp).padding(vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(headline.text, style = MaterialTheme.typography.bodyLarge.copy(fontFamily = Newsreader))
                    Text(headline.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (link != null) PhIcon("arrow-square-out", tint = MaterialTheme.colorScheme.onSurfaceVariant, sizeDp = 18, contentDescription = null)
            }
        }
    }
}

@Composable
internal fun AddFeedForm(controller: SaverController, enabled: Boolean, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    // Not saveable: a link can hold a secret, and saved state leaves the app's process.
    var link by remember { mutableStateOf("") }
    var check by remember { mutableStateOf<Job?>(null) }
    var result by remember { mutableStateOf<SaverFeedCheck?>(null) }
    val start = {
        if (link.isNotBlank() && check == null) {
            result = null
            check = scope.launch {
                result = controller.checkFeed(link)
                check = null
            }
        }
    }
    Column(Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedTextField(link, {
            // What was found belongs to the link as it was.
            link = it; result = null; check?.cancel(); check = null
        }, label = { Text("Paste an RSS, Atom or JSON Feed link") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { start() }))
        when (val found = result) {
            null -> CremaButton(onClick = start, label = if (check != null) "Checking the feed…" else "Check", enabled = link.isNotBlank() && check == null, variant = CremaButtonVariant.Outlined)
            is SaverFeedCheck.Refused -> {
                Text(found.why, style = MaterialTheme.typography.bodyMedium)
                CremaButton(onClick = start, label = "Check again", variant = CremaButtonVariant.Outlined)
            }
            is SaverFeedCheck.Found -> {
                val items = found.reading.items
                Text("${found.feed.name} · ${saverFeedCount(items, found.reading.atUnixMs)}", style = MaterialTheme.typography.bodyLarge)
                items.firstOrNull()?.let { Text("“${it.title}”", style = MaterialTheme.typography.bodyMedium) }
                CremaButton(onClick = { controller.addFeed(found); close() }, label = "Add", enabled = enabled)
            }
        }
        Text("Shown with its name as the source.", style = MaterialTheme.typography.bodySmall)
    }
}
