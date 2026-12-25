package coffee.crema.saver

import android.content.Context
import android.net.Uri
import coffee.crema.core.SaverFeedContent
import coffee.crema.core.SaverFeedProblem
import coffee.crema.core.SaverFeedReading
import coffee.crema.core.SaverPlace
import coffee.crema.core.SaverWeather
import coffee.crema.core.saverFeedsMax
import coffee.crema.core.saverWikipediaKey
import coffee.crema.persist.SafeFile
import coffee.crema.persist.StoreHealth
import coffee.crema.persist.StoreLock
import coffee.crema.persist.Stores
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

@Serializable internal enum class SaverBackground { Clock, Photos, Black }
@Serializable internal enum class SaverCorner { BottomLeft, BottomRight, TopLeft, TopRight }

/** Appearance and source toggles belong to this display only, not the hub. */
@Serializable
internal data class SaverPrefs(
    val background: SaverBackground = SaverBackground.Clock,
    val folderOn: Boolean = true,
    val deviceOn: Boolean = true,
    val googleOn: Boolean = true,
    val everySeconds: Int = 30,
    val fit: Boolean = false,
    val brightness: Int = 70,
    val nightOn: Boolean = true,
    val nightStart: Int = 22 * 60,
    val nightEnd: Int = 6 * 60,
    val clockOn: Boolean = true,
    val machineOn: Boolean = true,
    val beansOn: Boolean = false,
    val lastShotOn: Boolean = false,
    val corner: SaverCorner = SaverCorner.BottomLeft,
    /** Off without a place, so nothing is fetched before one is chosen. */
    val weatherOn: Boolean = false,
    val weatherPlace: SaverPlace? = null,
    val headlinesOn: Boolean = false,
    /** Wikipedia's own switch, under [headlinesOn]. */
    val wikipediaOn: Boolean = true,
    /** Their links can hold a secret. They are in backups, unlike the rest of the saver ([headlinesForBackup]). */
    val feeds: List<SaverFeed> = emptyList(),
    val headlinesAtOnce: Int = 1,
) {
    fun normalized() = copy(
        everySeconds = everySeconds.takeIf { it in listOf(10, 30, 60, 300) } ?: 30,
        brightness = brightness.coerceIn(1, 100),
        nightStart = nightStart.coerceIn(0, 1439), nightEnd = nightEnd.coerceIn(0, 1439),
        weatherOn = weatherOn && weatherPlace != null,
        feeds = feeds.take(saverFeedsMax().toInt()),
        headlinesAtOnce = headlinesAtOnce.coerceIn(1, 3),
    )
    fun enabled(source: PickedPhotoSource) = when (source) {
        PickedPhotoSource.Device -> deviceOn
        PickedPhotoSource.GooglePhotos -> googleOn
    }
    fun withSource(source: PickedPhotoSource, on: Boolean) = when (source) {
        PickedPhotoSource.Device -> copy(deviceOn = on)
        PickedPhotoSource.GooglePhotos -> copy(googleOn = on)
    }
}

internal data class SaverCopyProgress(
    val source: PickedPhotoSource,
    val total: Int,
    val result: PhotoImportResult = PhotoImportResult(),
    val stopping: Boolean = false,
)

/** One thing the saver keeps fresh from the network. */
internal sealed interface SaverFetch {
    data class Weather(val place: SaverPlace) : SaverFetch
    data class Feed(val feed: SaverFeed) : SaverFetch
    data object Wikipedia : SaverFetch
}

/** What reading a pasted link once came to. */
internal sealed interface SaverFeedCheck {
    data class Refused(val why: String) : SaverFeedCheck
    data class Found(val feed: SaverFeed, val reading: SaverFeedReading) : SaverFeedCheck {
        override fun toString() = "Found($feed)"
    }
}

internal data class SaverLibraryUi(
    val prefs: SaverPrefs = SaverPrefs(),
    val folder: FolderListing = FolderListing.NotChosen,
    val copies: List<CopiedPhoto> = emptyList(),
    val ready: Boolean = false,
    val busy: Boolean = true,
    val copying: SaverCopyProgress? = null,
    val completedCopy: SaverCopyProgress? = null,
    val newPhotos: Set<SaverPhoto> = emptySet(),
    val unavailable: Set<SaverPhoto> = emptySet(),
    /** The last reading, perhaps old; the core says whether it still shows. */
    val weather: SaverWeather? = null,
    /** Each feed's last good read by its key, perhaps old; the core says which still show. */
    val headlines: Map<String, SaverFeedReading> = emptyMap(),
    /** What went wrong with a feed's last read; none after a good one. */
    val feedProblems: Map<String, SaverFeedProblem> = emptyMap(),
) {
    /** Items' links can hold a secret, as feeds' own can: neither is ever in text about this state. */
    override fun toString() = "SaverLibraryUi(ready=$ready, busy=$busy, headlines=${headlines.mapValues { it.value.items.size }}, feedProblems=$feedProblems)"

    /** What the saver reads from the network now. */
    fun wanted(): Set<SaverFetch> = if (!ready) emptySet() else buildSet {
        if (prefs.weatherOn) prefs.weatherPlace?.let { add(SaverFetch.Weather(it)) }
        if (prefs.headlinesOn) {
            if (prefs.wikipediaOn) add(SaverFetch.Wikipedia)
            prefs.feeds.forEach { add(SaverFetch.Feed(it)) }
        }
    }

    /** The reads whose headlines may show, Wikipedia first. */
    fun shownReadings(): List<SaverFeedReading> = if (!prefs.headlinesOn) emptyList() else
        (listOfNotNull(saverWikipediaKey().takeIf { prefs.wikipediaOn }) + prefs.feeds.map { it.key }).mapNotNull(headlines::get)

    fun photos(): Set<SaverPhoto> = ((folder as? FolderListing.Ready)?.photos.orEmpty() + copies).toSet()

    /** Session-local marks, at most one per current photo (500 folder + 200 copies).
     *  Startup establishes the baseline. New marks last until acknowledged,
     *  removed/forgotten, or process restart; unavailable marks last until a
     *  successful read, membership loss, or restart. No extra persistent index. */
    fun refreshed(folder: FolderListing, copies: List<CopiedPhoto>): SaverLibraryUi {
        val next = copy(folder = folder, copies = copies)
        val members = next.photos()
        val additions = if (ready) members - photos() else emptySet()
        return next.copy(newPhotos = (newPhotos + additions).intersect(members), unavailable = unavailable.intersect(members))
    }
}

/** ViewModel-owned local feature. UI state lives separately from MainUiState;
 *  nothing in this controller can send a machine command or reset activity.
 *  Picker results carry the epoch at launch, so Erase invalidates even a late
 *  result. Writes and erase share the saver lane; the initial load observes
 *  the app's StoreLock so a replacement VM cannot load a half-erased library.
 */
internal class SaverController(
    context: Context,
    private val scope: CoroutineScope,
    private val weatherSource: SaverWeatherSource = SaverWeatherSource(),
    private val feedSource: SaverFeedSource = SaverFeedSource(),
    private val now: () -> Long = System::currentTimeMillis,
    private val notice: (String) -> Unit,
) {
    val folder = SaverFolder(context)
    val copied = CopiedPhotoStore(context)
    private val file = File(context.noBackupFilesDir, "saver/appearance.json")
    // Holds the place's position, so out of backups like the place itself.
    private val weatherFile = File(context.noBackupFilesDir, "saver/weather.json")
    /** The last headlines with their pages' links, without their feeds' own. */
    private val feedsFile = File(context.noBackupFilesDir, "saver/feeds.json")
    private val json = Json { ignoreUnknownKeys = true; coerceInputValues = true }
    private val _state = MutableStateFlow(SaverLibraryUi())
    val state = _state.asStateFlow()
    private var epoch = 0L
    private var erasing = false
    private var work: Job? = null
    private var importWork: Job? = null
    /** When each source was last asked, this session. */
    private val tried = ConcurrentHashMap<SaverFetch, Long>()
    /** The settings are in [state], or won't be: the photos may still be loading. */
    private val prefsRead = CompletableDeferred<Unit>()
    private companion object {
        val lane = Mutex()
        /** From one try of a source to the next; after a good one the core's refresh time is longer. */
        const val FETCH_RETRY_MS = 5 * 60_000L
    }

    init {
        work = scope.launch {
            try {
                StoreLock.mutex.withLock {
                    lane.withLock {
                        if (!erasing) {
                            val prefs = readPrefs()
                            _state.update { it.copy(prefs = prefs) }
                            prefsRead.complete(Unit)
                            if (!folder.cleanupAtLoad()) notice("Couldn't clear temporary screensaver photos; cleanup will be retried")
                            _state.value = readLibrary(prefs).copy(weather = readWeather(), headlines = readHeadlines())
                        }
                    }
                }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) {
                if (!erasing) {
                    // The settings stay: the next save, or a backup, would lose them.
                    _state.value = SaverLibraryUi(prefs = _state.value.prefs, ready = true, busy = false)
                    notice("Couldn't read screensaver sources. Choose again or check your photos.")
                }
            }
        }.also { it.invokeOnCompletion { prefsRead.complete(Unit) } }
    }

    /** Whether [headlinesForBackup] says what is stored. */
    val isLoaded: Boolean get() = prefsRead.isCompleted

    suspend fun awaitLoaded() = prefsRead.await()

    /**
     * A backup's headlines over this device's. Unless [replace], ones set up
     * here stay. False when they couldn't be stored; nothing changed then.
     * A restore holds [StoreLock], which this controller's own load waits for:
     * so this never waits for that load, and before it reads the files itself.
     */
    suspend fun restoreHeadlines(backup: JsonObject, replace: Boolean): Boolean = scope.async {
        lane.withLock {
            if (erasing) return@withLock false
            val (old, read) = if (isLoaded) _state.value.prefs to _state.value.headlines else readPrefs() to readHeadlines()
            if (!replace && old.headlinesForBackup() != null) return@withLock true
            val next = old.withHeadlinesFrom(backup, feedSource::link)
            try { savePrefs(next) } catch (e: CancellationException) { throw e } catch (_: Exception) { return@withLock false }
            val kept = next.feeds.mapTo(mutableSetOf(saverWikipediaKey())) { it.key }
            _state.update { it.copy(prefs = next, feedProblems = it.feedProblems.filterKeys(kept::contains)) }
            keepHeadlines(read.filterKeys(kept::contains))
            true
        }
    }.await()

    private suspend fun readPrefs(): SaverPrefs = withContext(Dispatchers.IO) {
        val (prefs, health) =
            if (!file.exists()) SaverPrefs() to StoreHealth.ABSENT
            else try { json.decodeFromString<SaverPrefs>(file.readText()).normalized() to StoreHealth.OK }
            catch (_: IOException) { SaverPrefs() to StoreHealth.UNAVAILABLE }
            catch (_: Exception) { SaverPrefs() to StoreHealth.DAMAGED }
        // A backup made now says what it is missing. The file isn't kept aside to share: it can hold a feed's secret.
        Stores.recordHealth(file, "screensaver settings", health)
        prefs
    }
    private suspend fun savePrefs(prefs: SaverPrefs) = withContext(Dispatchers.IO) {
        SafeFile.write(file, json.encodeToString(prefs.normalized()), keepBackup = false)
        Stores.recordHealth(file, "screensaver settings", StoreHealth.OK)
    }
    private suspend fun readWeather(): SaverWeather? = withContext(Dispatchers.IO) {
        if (!weatherFile.exists()) null
        else try { json.decodeFromString<SaverWeather>(weatherFile.readText()) } catch (_: Exception) { null }
    }
    private suspend fun readHeadlines(): Map<String, SaverFeedReading> = withContext(Dispatchers.IO) {
        if (!feedsFile.exists()) emptyMap()
        else try { json.decodeFromString<List<SaverFeedReading>>(feedsFile.readText()).associateBy { it.key } } catch (_: Exception) { emptyMap() }
    }
    private suspend fun readLibrary(prefs: SaverPrefs, refreshFolder: Boolean = true): SaverLibraryUi {
        val listing = if (refreshFolder) folder.list() else _state.value.folder
        val copies = copied.list()
        return _state.value.refreshed(listing, copies).copy(prefs = prefs, ready = true, busy = false, copying = null)
    }

    // Used by the already-running saver listing, not another provider watcher.
    fun observeFolder(listing: FolderListing.Ready) {
        if (erasing || _state.value.busy) return
        val current = _state.value.folder as? FolderListing.Ready ?: return
        if (current.tree == listing.tree) _state.value = _state.value.refreshed(listing, _state.value.copies)
    }

    fun markRead(photo: SaverPhoto, available: Boolean) {
        if (erasing) return
        _state.update { state ->
            if (photo !in state.photos()) state
            else state.copy(unavailable = if (available) state.unavailable - photo else state.unavailable + photo)
        }
    }

    fun acknowledgeNew(photos: Set<SaverPhoto>) {
        if (!erasing) _state.update { it.copy(newPhotos = it.newPhotos - photos) }
    }

    /** Main-thread UI entry. Busy operations don't queue additional imports. */
    fun pickerToken(): Long? = epoch.takeIf { !erasing && _state.value.ready && !_state.value.busy }

    private fun edit(token: Long? = pickerToken(), refresh: Boolean = true, refreshFolder: Boolean = true, block: suspend (SaverPrefs) -> SaverPrefs) {
        if (token == null || token != pickerToken()) return
        _state.value = _state.value.copy(busy = true)
        work = scope.launch {
            try {
                lane.withLock {
                    if (erasing || token != epoch) return@withLock
                    val old = _state.value.prefs
                    val next = block(old).normalized()
                    if (token != epoch) return@withLock
                    val prefs = if (next == old) old else try {
                        savePrefs(next)
                        next
                    } catch (e: CancellationException) { throw e }
                    catch (_: Exception) { notice("Couldn't save screensaver appearance"); old }
                    _state.value = _state.value.copy(prefs = prefs)
                    val loaded = if (refresh) readLibrary(prefs, refreshFolder) else _state.value.copy(prefs = prefs, busy = false)
                    if (token == epoch) _state.value = loaded
                }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) {
                if (token == epoch) notice("Couldn't read or change screensaver photos")
            } finally {
                if (token == epoch) _state.value = _state.value.copy(busy = false, copying = null)
            }
        }
    }

    fun refresh() = edit { it }
    fun update(change: (SaverPrefs) -> SaverPrefs) = edit(refresh = false) { change(it) }
    fun chooseFolder(token: Long?, uri: Uri) = edit(token) { prefs ->
        if (folder.choose(uri)) prefs.copy(folderOn = true)
        else { notice("Couldn't open that folder. Your previous folder was kept."); prefs }
    }
    fun forgetFolder() = edit { prefs ->
        if (!folder.clear()) notice("Couldn't forget the screensaver folder")
        prefs
    }
    fun add(token: Long?, source: PickedPhotoSource, uris: List<Uri>, edge: Int) {
        if (uris.isEmpty()) return
        edit(token, refreshFolder = false) { prefs ->
            val initial = SaverCopyProgress(source, uris.size)
            _state.update { it.copy(copying = initial, completedCopy = null) }
            coroutineScope {
                val task = async {
                    copied.add(source, uris, edge) { result ->
                        // IO callback follows each completed outcome, including
                        // durable writes. Erase clears copying synchronously;
                        // a late callback cannot recreate it.
                        _state.update { state ->
                            val active = state.copying ?: return@update state
                            state.copy(copying = active.copy(result = result))
                        }
                    }
                }
                importWork = task
                try { task.await() }
                catch (e: CancellationException) { currentCoroutineContext().ensureActive() }
                finally { importWork = null }
            }
            val completed = _state.value.copying ?: initial
            _state.update { it.copy(copying = null, completedCopy = completed) }
            if (completed.result.added > 0) prefs.withSource(source, true) else prefs
        }
    }

    fun cancelImport() {
        if (erasing || _state.value.copying == null) return
        _state.update { state -> state.copy(copying = state.copying?.copy(stopping = true)) }
        importWork?.cancel()
    }

    suspend fun searchPlaces(name: String): FoundPlaces = weatherSource.places(name)

    fun chooseWeatherPlace(place: SaverPlace) = edit(refresh = false) { prefs ->
        if (place != prefs.weatherPlace) dropWeather()
        prefs.copy(weatherPlace = place, weatherOn = true)
    }

    fun forgetWeatherPlace() = edit(refresh = false) { prefs ->
        dropWeather()
        prefs.copy(weatherPlace = null, weatherOn = false)
    }

    /** In [lane]: the old place's reading and position go with it. */
    private suspend fun dropWeather() {
        withContext(Dispatchers.IO) { SafeFile.erase(weatherFile) }
        _state.update { it.copy(weather = null) }
    }

    /** Checks a pasted link by reading it once. Adds nothing. */
    suspend fun checkFeed(pasted: String): SaverFeedCheck {
        val link = feedSource.link(pasted)
        val url = link.url
        val host = link.host
        if (url == null || host == null) return SaverFeedCheck.Refused(saverFeedRefusal(link.problem ?: SaverFeedProblem.BadLink))
        if (_state.value.prefs.feeds.any { it.url == url }) return SaverFeedCheck.Refused("You already have this feed.")
        val content = feedSource.feed(url, host, link.wasHttp)
        content.problem?.let { return SaverFeedCheck.Refused(saverFeedRefusal(it)) }
        val feed = SaverFeed(UUID.randomUUID().toString(), url, host, content.name)
        return SaverFeedCheck.Found(feed, feed.reading(content))
    }

    fun addFeed(found: SaverFeedCheck.Found) = edit(refresh = false) { prefs ->
        if (prefs.feeds.size >= saverFeedsMax().toInt() || prefs.feeds.any { it.url == found.feed.url }) prefs
        else {
            keepHeadlines(_state.value.headlines + (found.feed.key to found.reading))
            prefs.copy(feeds = prefs.feeds + found.feed)
        }
    }

    fun removeFeed(key: String) = edit(refresh = false) { prefs ->
        keepHeadlines(_state.value.headlines - key)
        _state.update { it.copy(feedProblems = it.feedProblems - key) }
        prefs.copy(feeds = prefs.feeds.filter { it.key != key })
    }

    private fun SaverFeed.reading(content: SaverFeedContent) = SaverFeedReading(key, "$name · your feed", content.items, now())

    /** In [lane]. The file is a copy for the next start only: the rows work without it. */
    private suspend fun keepHeadlines(headlines: Map<String, SaverFeedReading>) {
        _state.update { it.copy(headlines = headlines) }
        withContext(Dispatchers.IO) { runCatching { SafeFile.write(feedsFile, json.encodeToString(headlines.values.toList()), keepBackup = false) } }
    }

    /**
     * Keeps the weather and the feeds fresh while collected: the saver runs it
     * while it is up and not dimmed. Asks for nothing that is off or not set
     * up. A failure keeps the last reading. No source is asked twice in 5 min,
     * even when the saver closes and comes back; a new place or feed is a
     * source of its own, asked at once.
     */
    suspend fun keepFresh() {
        _state.map { it.wanted() }.distinctUntilChanged().collectLatest { wanted ->
            coroutineScope { for (what in wanted) launch { keepFresh(what) } }
        }
    }

    private suspend fun keepFresh(what: SaverFetch) {
        while (true) {
            val due = when (what) {
                is SaverFetch.Weather -> saverWeatherDueMs(_state.value.weather, what.place, now())
                is SaverFetch.Feed -> saverFeedDueMs(_state.value.headlines[what.feed.key]?.atUnixMs, now())
                SaverFetch.Wikipedia -> saverFeedDueMs(_state.value.headlines[saverWikipediaKey()]?.atUnixMs, now())
            }
            // The last try counts too: it may have failed, or been cut short by a touch.
            val sinceTried = tried[what]?.let { now() - it }?.takeIf { it >= 0 }
            val wait = maxOf(due, if (sinceTried == null) 0 else FETCH_RETRY_MS - sinceTried)
            if (wait > 0) { delay(wait); continue }
            tried[what] = now()
            when (what) {
                is SaverFetch.Weather -> weatherSource.weather(what.place, now)?.let { reading -> keep(what) { keepWeather(reading) } }
                is SaverFetch.Feed -> keepFeed(what, what.feed.key, feedSource.feed(what.feed.url, what.feed.host)) { what.feed.reading(it) }
                SaverFetch.Wikipedia -> keepFeed(what, saverWikipediaKey(), feedSource.wikipedia(now())) {
                    SaverFeedReading(saverWikipediaKey(), it.name, it.items, now())
                }
            }
        }
    }

    private suspend fun keepFeed(what: SaverFetch, key: String, content: SaverFeedContent, reading: (SaverFeedContent) -> SaverFeedReading) {
        val problem = content.problem
        keep(what) {
            _state.update { it.copy(feedProblems = if (problem == null) it.feedProblems - key else it.feedProblems + (key to problem)) }
            if (problem == null) keepHeadlines(_state.value.headlines + (key to reading(content)))
        }
    }

    /** Runs [write] in [lane], unless [what] was switched off, removed or erased while it was read. */
    private suspend fun keep(what: SaverFetch, write: suspend () -> Unit) = lane.withLock {
        if (!erasing && what in _state.value.wanted()) write()
    }

    private suspend fun keepWeather(reading: SaverWeather) {
        _state.update { it.copy(weather = reading) }
        // A copy for the next start only: the row works without it.
        withContext(Dispatchers.IO) { runCatching { SafeFile.write(weatherFile, json.encodeToString(reading), keepBackup = false) } }
    }

    fun remove(photo: CopiedPhoto) = remove(setOf(photo))

    fun remove(photos: Set<CopiedPhoto>) = edit(refreshFolder = false) { prefs ->
        val selected = photos.intersect(_state.value.copies.toSet())
        val removed = copied.remove(selected)
        if (removed < selected.size) notice("Removed $removed of ${selected.size} Crema photo copies")
        prefs
    }

    /** Synchronous reset before Erase's non-cancellable disk half. */
    fun beginErase() {
        epoch++
        erasing = true
        folder.invalidate()
        work?.cancel()
        tried.clear()
        _state.value = SaverLibraryUi(ready = true)
    }

    /** Already under the app's StoreLock. No original file is erased. */
    suspend fun eraseLocked(): List<String> = lane.withLock {
        try {
            buildList {
                if (!runCatching { folder.clear() }.getOrDefault(false)) add("screensaver folder")
                if (!runCatching { copied.clear() }.getOrDefault(false)) add("screensaver photo copies")
                if (!runCatching { withContext(Dispatchers.IO) { SafeFile.erase(file) } }.getOrDefault(false)) add("screensaver appearance")
                else Stores.forget(file)
                if (!runCatching { withContext(Dispatchers.IO) { SafeFile.erase(weatherFile) } }.getOrDefault(false)) add("screensaver weather")
                if (!runCatching { withContext(Dispatchers.IO) { SafeFile.erase(feedsFile) } }.getOrDefault(false)) add("screensaver headlines")
            }
        } finally {
            erasing = false
            _state.value = SaverLibraryUi(ready = true, busy = false)
        }
    }
}
