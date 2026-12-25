package coffee.crema.saver

import coffee.crema.core.SaverPlace
import coffee.crema.core.SaverWeather
import coffee.crema.core.SaverWeatherLine
import coffee.crema.core.saverPlaceSearchUrlJson
import coffee.crema.core.saverPlacesJson
import coffee.crema.core.saverWeatherDueMsJson
import coffee.crema.core.saverWeatherJson
import coffee.crema.core.saverWeatherLineJson
import coffee.crema.core.saverWeatherReplyMax
import coffee.crema.core.saverWeatherUrlJson
import coffee.crema.ui.coreJson
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer

@Serializable
private data class ReadingInput(val reply: String, val place: SaverPlace, val atUnixMs: Long)

@Serializable
private data class DueInput(val weather: SaverWeather?, val place: SaverPlace, val nowUnixMs: Long)

@Serializable
private data class LineInput(
    val weather: SaverWeather, val place: SaverPlace, val fahrenheit: Boolean, val readAt: String, val nowUnixMs: Long,
)

/** What a place search found; empty is "no such place", null couldn't be asked. */
internal typealias FoundPlaces = List<SaverPlace>?

/**
 * Open-Meteo over [SaverHttp] (#830, D4). The core writes the URLs
 * and reads the replies (`saver_weather.rs`, with the non-commercial terms);
 * this only carries them. Nothing here decides when to ask.
 */
internal class SaverWeatherSource(private val http: SaverHttp = SaverHttp()) {
    /** The reply's text, or null: the last reading stays whatever went wrong. */
    private suspend fun get(url: String): String? = (http.text(url, saverWeatherReplyMax().toLong()) as? SaverReply.Text)?.text

    suspend fun places(name: String): FoundPlaces {
        val url = coreJson.decodeFromString(
            String.serializer().nullable, saverPlaceSearchUrlJson(coreJson.encodeToString(String.serializer(), name)),
        ) ?: return emptyList()
        val reply = get(url) ?: return null
        return coreJson.decodeFromString(
            ListSerializer(SaverPlace.serializer()).nullable, saverPlacesJson(coreJson.encodeToString(String.serializer(), reply)),
        )
    }

    suspend fun weather(place: SaverPlace, now: () -> Long): SaverWeather? {
        val url = coreJson.decodeFromString(
            String.serializer().nullable, saverWeatherUrlJson(coreJson.encodeToString(SaverPlace.serializer(), place)),
        ) ?: return null
        val reply = get(url) ?: return null
        val input = coreJson.encodeToString(ReadingInput.serializer(), ReadingInput(reply, place, now()))
        return coreJson.decodeFromString(SaverWeather.serializer().nullable, saverWeatherJson(input))
    }
}

internal fun saverWeatherDueMs(weather: SaverWeather?, place: SaverPlace, nowMs: Long): Long =
    saverWeatherDueMsJson(coreJson.encodeToString(DueInput.serializer(), DueInput(weather, place, nowMs))).toLong()

internal fun saverWeatherLine(weather: SaverWeather?, place: SaverPlace?, tempUnit: String, nowMs: Long): SaverWeatherLine? {
    if (weather == null || place == null) return null
    return runCatching {
        val input = LineInput(weather, place, tempUnit == "F", saverClockText(weather.atUnixMs), nowMs)
        coreJson.decodeFromString(
            SaverWeatherLine.serializer().nullable, saverWeatherLineJson(coreJson.encodeToString(LineInput.serializer(), input)),
        )
    }.getOrNull()
}
