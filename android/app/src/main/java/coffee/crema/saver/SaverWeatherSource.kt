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
import coffee.crema.net.HttpClients
import coffee.crema.ui.coreJson
import io.ktor.client.HttpClient
import io.ktor.client.request.header
import io.ktor.client.request.prepareGet
import io.ktor.client.statement.bodyAsChannel
import io.ktor.http.HttpHeaders
import io.ktor.http.isSuccess
import io.ktor.utils.io.readRemaining
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.io.readByteArray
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
 * Open-Meteo over the shared HTTP client (#830, D4). The core writes the URLs
 * and reads the replies (`saver_weather.rs`, with the non-commercial terms);
 * this only carries them. Nothing here decides when to ask.
 */
internal class SaverWeatherSource(client: () -> HttpClient = { HttpClients.create(connectTimeoutMs = 10_000, socketTimeoutMs = 15_000) }) {
    private val http by lazy(client)

    /** The reply's text, or null: no network, a refusal, or more than the core reads. */
    private suspend fun get(url: String): String? = withContext(Dispatchers.IO) {
        try {
            withTimeoutOrNull(60_000) {
                http.prepareGet(url) { header(HttpHeaders.UserAgent, "crema-app") }.execute { response ->
                    if (!response.status.isSuccess()) return@execute null
                    val max = saverWeatherReplyMax().toLong()
                    val bytes = response.bodyAsChannel().readRemaining(max + 1).readByteArray()
                    bytes.takeIf { it.size <= max }?.decodeToString()
                }
            }
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { null }
    }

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
