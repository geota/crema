package coffee.crema.widget

import android.app.AlarmManager
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.text.format.DateUtils
import android.util.AtomicFile
import android.util.Log
import androidx.glance.appwidget.updateAll
import coffee.crema.core.WidgetAction
import coffee.crema.core.WidgetClock
import coffee.crema.core.WidgetPanel
import coffee.crema.core.WidgetPower
import coffee.crema.core.WidgetPowerStatus
import coffee.crema.core.WidgetSnapshot
import coffee.crema.core.WidgetTone
import coffee.crema.core.WidgetView
import coffee.crema.core.widgetRecordJson
import coffee.crema.core.widgetViewJson
import coffee.crema.ui.coreJson
import coffee.crema.ProcessScope
import coffee.crema.headless.WindowNotice
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import java.io.File
import java.text.DateFormat
import java.util.Date
import kotlin.math.abs

/** What the widgets draw now: the core's words, and what a drawing needs of the snapshot itself. */
data class WidgetDrawing(val view: WidgetView, val theme: String = "", val shotId: String? = null)

/**
 * The home-screen widget's one snapshot (#824), in memory and in
 * `widget.json`, and what the widgets draw from it. The core decides
 * whether a snapshot is worth storing and what it says at a given time; the
 * file is device state, never backed up, and an unreadable one reads as Not
 * connected.
 *
 * Process-wide: a session writes it, and the widget is drawn with or without
 * one.
 */
object WidgetStore {
    const val FILE_NAME = "widget.json"
    private const val TAG = "CremaWidget"

    private val lock = Mutex()

    /** One at a time, in the order they were asked: a failure never lands
     *  before the ask it answers, nor after its session's end. */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private val lane = Dispatchers.IO.limitedParallelism(1)
    private var loadedFrom: File? = null
    private var stored: String? = null
    private var last: WidgetSnapshot? = null
    private var armedAt = 0L

    private val _drawing = MutableStateFlow(WidgetDrawing(NOT_CONNECTED))
    val drawing: StateFlow<WidgetDrawing> = _drawing.asStateFlow()

    private val _placed = MutableStateFlow(false)

    /** A widget is on a home screen: with none, nothing is written. */
    val placed: StateFlow<Boolean> = _placed.asStateFlow()

    private fun file(context: Context) = File(context.noBackupFilesDir, FILE_NAME)

    /** Ask the system which widgets there are. */
    fun checkPlaced(context: Context) {
        _placed.value = runCatching {
            AppWidgetManager.getInstance(context)
                .getAppWidgetIds(ComponentName(context, CremaWidgetReceiver::class.java)).isNotEmpty()
        }.getOrDefault(false)
    }

    /** Store what [next] makes of the last snapshot, if the core says it is
     *  worth it, and redraw. */
    suspend fun record(context: Context, next: (WidgetSnapshot?) -> WidgetSnapshot): Unit = withContext(lane) {
        val changed = lock.withLock {
            load(context)
            val input = coreJson.encodeToString(RecordInput.serializer(), RecordInput(last, next(last)))
            val out = runCatching { widgetRecordJson(input) }.onFailure { Log.w(TAG, "record: ${it.javaClass.simpleName}") }
                .getOrNull()?.takeIf { it != "null" } ?: return@withLock false
            last = coreJson.decodeFromString(WidgetSnapshot.serializer(), out)
            stored = out
            save(context, out)
            show(context)
            true
        }
        if (changed) update(context)
    }

    /** Draw the stored snapshot as it reads now. */
    suspend fun redraw(context: Context) {
        prepare(context)
        update(context)
    }

    /** The drawing as it reads now, for a widget about to compose: it updates nothing itself. */
    suspend fun prepare(context: Context) = withContext(lane) {
        lock.withLock {
            load(context)
            show(context)
        }
    }

    /** Run [work] in the process's own scope, after what was posted before. */
    fun post(work: suspend () -> Unit): Job = ProcessScope.io.launch(lane) { work() }

    /** A Wake or [sleep] was tapped: it shows at once, before a session is up to say so. */
    fun asked(context: Context, sleep: Boolean) = power(
        context, WidgetPower(if (sleep) WidgetPowerStatus.Sleeping else WidgetPowerStatus.Waking, System.currentTimeMillis(), ""),
    )

    /** A headless window's [notice] (it ends after one, and maybe its session with it). */
    fun failed(context: Context, notice: WindowNotice) {
        val (status, why) = when (notice) {
            is WindowNotice.CouldNotWake -> WidgetPowerStatus.NotWoken to notice.why
            is WindowNotice.CouldNotSleep -> WidgetPowerStatus.NotAsleep to notice.why
            is WindowNotice.Unreachable ->
                (if (notice.sleep) WidgetPowerStatus.SleepUnreachable else WidgetPowerStatus.WakeUnreachable) to ""
            WindowNotice.SleepUnconfirmed -> WidgetPowerStatus.SleepUnconfirmed to ""
            WindowNotice.Busy -> WidgetPowerStatus.Busy to ""
            WindowNotice.StillAwake -> return
        }
        power(context, WidgetPower(status, System.currentTimeMillis(), why))
    }

    private fun power(context: Context, power: WidgetPower) {
        checkPlaced(context)
        if (!placed.value) return
        // The snapshot keeps its age: this says nothing about the DE1.
        post { record(context) { last -> (last ?: EMPTY).copy(power = power) } }
    }

    /** The session ends: nothing it said holds any more. A failure stays (the core keeps it). */
    suspend fun disconnected(context: Context) = record(context) { last ->
        (last ?: EMPTY).copy(
            capturedAtMs = System.currentTimeMillis(), connected = false, firmwareUpdate = false,
            state = null, substate = null, machineError = null, timeToReady = null, readyAtMs = null, run = null,
            power = null,
        )
    }

    /** Erase all data. What couldn't be deleted. */
    suspend fun erase(context: Context): List<String> = withContext(lane) {
        lock.withLock {
            AtomicFile(file(context)).delete()
            loadedFrom = file(context)
            stored = null
            last = null
            show(context)
        }
        update(context)
        if (file(context).exists()) listOf(FILE_NAME) else emptyList()
    }

    private fun load(context: Context) {
        val file = file(context)
        if (loadedFrom == file) return
        loadedFrom = file
        stored = runCatching { AtomicFile(file).readFully().decodeToString() }.getOrNull()
        last = stored?.let { runCatching { coreJson.decodeFromString(WidgetSnapshot.serializer(), it) }.getOrNull() }
    }

    private fun save(context: Context, text: String) {
        val file = AtomicFile(file(context))
        runCatching {
            val out = file.startWrite()
            runCatching { out.write(text.encodeToByteArray()) }.onFailure { file.failWrite(out) }.getOrThrow()
            file.finishWrite(out)
        }.onFailure { Log.w(TAG, "save: ${it.javaClass.simpleName}") }
    }

    /** Outside [lock]: a widget that starts to compose takes it, in [prepare]. */
    private suspend fun update(context: Context) {
        if (!placed.value) return
        runCatching { CremaWidget().updateAll(context) }.onFailure { Log.w(TAG, "update: ${it.javaClass.simpleName}") }
    }

    private fun show(context: Context) {
        val now = System.currentTimeMillis()
        val clock = WidgetClock(
            lastShot = last?.lastShot?.endedAtMs?.let { dayAndTime(context, it, now) },
            ready = last?.readyAtMs?.let(::time),
        )
        val view = runCatching {
            coreJson.decodeFromString(WidgetView.serializer(), widgetViewJson(stored, coreJson.encodeToString(WidgetClock.serializer(), clock), now))
        }.getOrDefault(NOT_CONNECTED)
        _drawing.value = WidgetDrawing(view, last?.theme.orEmpty(), last?.lastShot?.id)
        view.redrawAtMs?.let { arm(context, it, now) }
    }

    /**
     * The next redraw with no new snapshot, so a widget Crema no longer runs
     * for goes stale on time. An alarm that doesn't wake the device: nobody
     * reads the widget with the screen off. One armed a little early only
     * draws the same and arms the next.
     */
    private fun arm(context: Context, atMs: Long, now: Long) {
        if (!placed.value || armedAt > now && atMs in armedAt - 1_000..armedAt + REARM_SLACK_MS) return
        val pending = PendingIntent.getBroadcast(
            context, 0,
            Intent(context, CremaWidgetReceiver::class.java).setAction(CremaWidgetReceiver.ACTION_REDRAW),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        runCatching { context.getSystemService(AlarmManager::class.java).set(AlarmManager.RTC, atMs, pending) }
            .onSuccess { armedAt = atMs }
    }

    private fun time(ms: Long): String = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(ms))

    private fun dayAndTime(context: Context, ms: Long, now: Long): String = when {
        DateUtils.isToday(ms) -> time(ms)
        DateUtils.isToday(ms + DateUtils.DAY_IN_MILLIS) && abs(now - ms) < 2 * DateUtils.DAY_IN_MILLIS -> "yesterday ${time(ms)}"
        else -> DateUtils.formatDateTime(context, ms, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH)
    }

    @Serializable
    private data class RecordInput(val last: WidgetSnapshot?, val next: WidgetSnapshot)

    private const val REARM_SLACK_MS = 30_000L

    /** Tests share the process: forget what was loaded. */
    @androidx.annotation.VisibleForTesting
    internal fun resetForTest(placed: Boolean) {
        loadedFrom = null
        stored = null
        last = null
        armedAt = 0L
        _placed.value = placed
        _drawing.value = WidgetDrawing(NOT_CONNECTED)
    }
}

/** What shows if the core can't be asked. */
private val NOT_CONNECTED: WidgetView = WidgetPanel(
    eyebrow = "", title = "Not connected", corner = "", name = "", timer = false, value = "", unit = "",
    amount = "", amountUnit = "", bar = false, lines = emptyList(), buttons = emptyList(),
).let { WidgetView(tone = WidgetTone.Normal, stale = false, tap = WidgetAction.OpenBrew, small = it, medium = it, large = it) }

private val EMPTY = WidgetSnapshot(
    capturedAtMs = 0, connected = false, firmwareUpdate = false, canPower = false,
    units = coffee.crema.core.WidgetUnits(temp = "", weight = "", pressure = "", volume = ""), theme = "",
)
