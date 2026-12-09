package coffee.crema.saver

import android.content.Context
import android.net.Uri
import coffee.crema.persist.SafeFile
import coffee.crema.persist.StoreLock
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File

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
) {
    fun normalized() = copy(
        everySeconds = everySeconds.takeIf { it in listOf(10, 30, 60, 300) } ?: 30,
        brightness = brightness.coerceIn(1, 100),
        nightStart = nightStart.coerceIn(0, 1439), nightEnd = nightEnd.coerceIn(0, 1439),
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

internal data class SaverLibraryUi(
    val prefs: SaverPrefs = SaverPrefs(),
    val folder: FolderListing = FolderListing.NotChosen,
    val copies: List<CopiedPhoto> = emptyList(),
    val ready: Boolean = false,
    val busy: Boolean = true,
)

/** ViewModel-owned local feature. UI state lives separately from MainUiState;
 *  nothing in this controller can send a machine command or reset activity.
 *  Picker results carry the epoch at launch, so Erase invalidates even a late
 *  result. Writes and erase share the saver lane; the initial load observes
 *  the app's StoreLock so a replacement VM cannot load a half-erased library.
 */
internal class SaverController(context: Context, private val scope: CoroutineScope, private val notice: (String) -> Unit) {
    val folder = SaverFolder(context)
    val copied = CopiedPhotoStore(context)
    private val file = File(context.noBackupFilesDir, "saver/appearance.json")
    private val json = Json { ignoreUnknownKeys = true; coerceInputValues = true }
    private val _state = MutableStateFlow(SaverLibraryUi())
    val state = _state.asStateFlow()
    private var epoch = 0L
    private var erasing = false
    private var work: Job? = null
    private companion object { val lane = Mutex() }

    init {
        work = scope.launch {
            try {
                StoreLock.mutex.withLock {
                    lane.withLock {
                        if (!erasing) {
                            if (!folder.cleanupAtLoad()) notice("Couldn't clear temporary screensaver photos; cleanup will be retried")
                            _state.value = readLibrary(readPrefs())
                        }
                    }
                }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) {
                if (!erasing) {
                    _state.value = SaverLibraryUi(ready = true, busy = false)
                    notice("Couldn't read screensaver sources. Choose again or check your photos.")
                }
            }
        }
    }

    private suspend fun readPrefs(): SaverPrefs = withContext(Dispatchers.IO) {
        if (!file.exists()) SaverPrefs()
        else try { json.decodeFromString<SaverPrefs>(file.readText()).normalized() } catch (_: Exception) { SaverPrefs() }
    }
    private suspend fun savePrefs(prefs: SaverPrefs) = withContext(Dispatchers.IO) {
        SafeFile.write(file, json.encodeToString(prefs.normalized()), keepBackup = false)
    }
    private suspend fun readLibrary(prefs: SaverPrefs): SaverLibraryUi = SaverLibraryUi(
        prefs, folder.list(), copied.list(), ready = true, busy = false,
    )

    /** Main-thread UI entry. Busy operations don't queue additional imports. */
    fun pickerToken(): Long? = epoch.takeIf { !erasing && _state.value.ready && !_state.value.busy }

    private fun edit(token: Long? = pickerToken(), refresh: Boolean = true, block: suspend (SaverPrefs) -> SaverPrefs) {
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
                    val loaded = if (refresh) readLibrary(prefs) else _state.value.copy(prefs = prefs, busy = false)
                    if (token == epoch) _state.value = loaded
                }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) {
                if (token == epoch) notice("Couldn't read or change screensaver photos")
            } finally {
                if (token == epoch) _state.value = _state.value.copy(busy = false)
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
    fun add(token: Long?, source: PickedPhotoSource, uris: List<Uri>, edge: Int) = edit(token) { prefs ->
        val result = copied.add(source, uris, edge)
        if (result.overLimit > 0 || result.unreadable > 0 || result.writeFailed > 0) {
            notice(listOfNotNull(
                "Added ${result.added}",
                "${result.overLimit} over the 200 photos / 150 MB limit".takeIf { result.overLimit > 0 },
                "${result.unreadable} unreadable or too large".takeIf { result.unreadable > 0 },
                "${result.writeFailed} couldn't be saved".takeIf { result.writeFailed > 0 },
            ).joinToString(" · "))
        }
        if (result.added > 0) prefs.withSource(source, true) else prefs
    }
    fun remove(photo: CopiedPhoto) = edit { prefs ->
        if (!copied.remove(photo)) notice("Couldn't remove Crema's photo copy")
        prefs
    }

    /** Synchronous reset before Erase's non-cancellable disk half. */
    fun beginErase() {
        epoch++
        erasing = true
        folder.invalidate()
        work?.cancel()
        _state.value = SaverLibraryUi(ready = true)
    }

    /** Already under the app's StoreLock. No original file is erased. */
    suspend fun eraseLocked(): List<String> = lane.withLock {
        try {
            buildList {
                if (!runCatching { folder.clear() }.getOrDefault(false)) add("screensaver folder")
                if (!runCatching { copied.clear() }.getOrDefault(false)) add("screensaver photo copies")
                if (!runCatching { withContext(Dispatchers.IO) { SafeFile.erase(file) } }.getOrDefault(false)) add("screensaver appearance")
            }
        } finally {
            erasing = false
            _state.value = SaverLibraryUi(ready = true, busy = false)
        }
    }
}
