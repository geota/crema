package coffee.crema.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import coffee.crema.core.SaverPlace
import coffee.crema.saver.SaverController
import coffee.crema.saver.SaverPrefs
import coffee.crema.ui.fmt
import kotlinx.coroutines.launch

/** Weather on the screensaver (#830, D4): the switch, and the sheet that sets its place. */
@Composable
internal fun SaverWeatherRow(controller: SaverController, prefs: SaverPrefs, enabled: Boolean) {
    var choosing by rememberSaveable { mutableStateOf(false) }
    val place = prefs.weatherPlace
    CremaSettingsRow(
        place?.let { "Weather · ${it.name}" } ?: "Weather",
        if (place == null) "Set a place to show its weather." else "Open-Meteo, free, no account · every 30 min while the screensaver is up",
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            CremaButton(onClick = { choosing = true }, label = if (place == null) "Set a place" else "Change", enabled = enabled, variant = CremaButtonVariant.Text)
            CremaSwitch(prefs.weatherOn, { on ->
                // On needs a place first; choosing one turns it on.
                if (on && place == null) choosing = true else controller.update { it.copy(weatherOn = on) }
            }, modifier = Modifier.semantics { contentDescription = "Weather" }, enabled = enabled)
        }
    }
    if (choosing) WeatherPlaceDialog(controller, place, enabled) { choosing = false }
}

@Composable
private fun WeatherPlaceDialog(controller: SaverController, current: SaverPlace?, enabled: Boolean, close: () -> Unit) {
    AlertDialog(onDismissRequest = close, title = { Text("Weather location") }, text = { WeatherPlaceSearch(controller, current, enabled, close) },
        confirmButton = { CremaButton(onClick = close, label = "Done", variant = CremaButtonVariant.Text) })
}

@Composable
internal fun WeatherPlaceSearch(controller: SaverController, current: SaverPlace?, enabled: Boolean, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    var name by rememberSaveable { mutableStateOf("") }
    var searching by remember { mutableStateOf(false) }
    var found by remember { mutableStateOf(emptyList<SaverPlace>()) }
    var message by remember { mutableStateOf<String?>(null) }
    val search = {
        if (name.isNotBlank() && !searching) {
            searching = true
            message = null
            scope.launch {
                val places = controller.searchPlaces(name)
                found = places.orEmpty()
                message = when {
                    places == null -> "Couldn’t reach Open-Meteo. Check the connection and try again."
                    places.isEmpty() -> "No place found with that name."
                    else -> null
                }
                searching = false
            }
        }
    }
    Column(Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        OutlinedTextField(name, { name = it }, label = { Text("Type a place") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { search() }))
        CremaButton(onClick = search, label = if (searching) "Searching…" else "Search", enabled = name.isNotBlank() && !searching, variant = CremaButtonVariant.Outlined)
        message?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
        for (place in found) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f)) {
                Text(place.label, style = MaterialTheme.typography.bodyLarge)
                Text("${fmt("%.2f", place.latitude)}, ${fmt("%.2f", place.longitude)} · stored rounded to about 1 km".replace('-', '−'), style = MaterialTheme.typography.bodySmall)
            }
            CremaButton(onClick = { controller.chooseWeatherPlace(place); close() }, label = "Use", enabled = enabled)
        }
        if (current != null) Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Now: ${current.label}", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            CremaButton(onClick = { controller.forgetWeatherPlace(); close() }, label = "Remove", enabled = enabled, variant = CremaButtonVariant.Text, danger = true)
        }
        Text("Open-Meteo gets the name you search for. After that, only the rounded position is sent, in the weather request. " +
            "Not in backups. Weather data by Open-Meteo.com (CC BY 4.0).", style = MaterialTheme.typography.bodySmall)
    }
}
