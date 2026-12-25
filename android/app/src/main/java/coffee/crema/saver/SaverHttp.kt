package coffee.crema.saver

import coffee.crema.core.SaverFeedProblem
import coffee.crema.net.HttpClients
import io.ktor.client.engine.HttpClientEngine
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
import java.net.ConnectException
import javax.net.ssl.SSLException

/** What a fetch for the saver came to. */
internal sealed interface SaverReply {
    class Text(val text: String) : SaverReply
    /** [noHttps]: the server is there, but doesn't answer over https. */
    data class Failed(val problem: SaverFeedProblem, val noHttps: Boolean = false) : SaverReply
}

/**
 * The saver's fetches (#830), for the weather and the feeds, over the shared
 * HTTP client: https only, redirects included, so a feed can't send this
 * device to a plain-http page on the home network. It keeps no cookies and
 * says only "crema-app".
 *
 * An address may hold a secret token, and an HTTP exception quotes its
 * address: no exception leaves here, and none is logged.
 */
internal class SaverHttp(engine: HttpClientEngine? = null) {
    // No retries of its own: a source that fails is asked again when the saver's 5 min are up.
    private val http by lazy { HttpClients.create(connectTimeoutMs = 10_000, socketTimeoutMs = 15_000, engine = engine, retries = false) }

    /** The reply as UTF-8 text, reading at most [max] bytes of it (after decompression). */
    suspend fun text(url: String, max: Long, headers: Map<String, String> = emptyMap()): SaverReply = withContext(Dispatchers.IO) {
        try {
            withTimeoutOrNull(60_000) {
                http.prepareGet(url) {
                    header(HttpHeaders.UserAgent, "crema-app")
                    headers.forEach { (name, value) -> header(name, value) }
                }.execute { response ->
                    // Ktor doesn't follow a redirect from https to http: it comes back as it is.
                    val sentTo = response.headers[HttpHeaders.Location].takeIf { response.status.value in 300..399 }
                    if (sentTo?.startsWith("http://", ignoreCase = true) == true) return@execute SaverReply.Failed(SaverFeedProblem.HttpOnly)
                    if (!response.status.isSuccess()) return@execute UNREACHABLE
                    val bytes = response.bodyAsChannel().readRemaining(max + 1).readByteArray()
                    if (bytes.size > max) return@execute SaverReply.Failed(SaverFeedProblem.TooLarge)
                    try { SaverReply.Text(bytes.decodeToString(throwOnInvalidSequence = true)) }
                    catch (_: CharacterCodingException) { SaverReply.Failed(SaverFeedProblem.TextFormat) }
                }
            } ?: UNREACHABLE
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) {
            val causes = generateSequence<Throwable>(e) { it.cause }.take(10)
            UNREACHABLE.copy(noHttps = causes.any { it is SSLException || it is ConnectException })
        }
    }

    private companion object { val UNREACHABLE = SaverReply.Failed(SaverFeedProblem.Unreachable) }
}
