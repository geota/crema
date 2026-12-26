package coffee.crema.ui

import android.os.SystemClock
import coffee.crema.ble.BleLink
import coffee.crema.ble.UrgentWriteGate
import coffee.crema.ble.SettingWriteOrder
import coffee.crema.ble.SettingWriteOrder.Drop
import coffee.crema.core.Command
import coffee.crema.core.CoreOutput
import coffee.crema.core.Event
import coffee.crema.core.WriteTarget
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicReference
import kotlin.reflect.KClass
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json

/** The link each device had as the core made an output: its writes belong to
 *  these, and end with them ([BleLink]). */
internal class OutputLinks(
    val de1: BleLink,
    val scale: BleLink,
    val doseScale: BleLink,
    val grinder: BleLink,
)

/**
 * The core lane: the single-threaded home for applying every `CoreOutput` and
 * for the heavy FFI calls (review #28), plus the command path that carries an
 * output's writes to the DE1 and the scale (MainViewModel breakup step 1).
 *
 * The generated bridge is synchronous blocking JNA and the VM's scope runs on
 * Main — so the profile upload chain janked the UI thread at the most
 * latency-sensitive moment, and event application ran concurrently from three
 * threads (the two BLE manager scopes + Main), racing the ticker
 * check-then-act guards. All output now applies on [dispatcher] (FIFO per
 * sender), and the heavy paths (startShot, the heartbeat clock) run their
 * bridge calls there instead of Main.
 *
 * What each [Event] does is registered with [on] by whoever owns the state it
 * changes; this class only routes. A field a handler writes is lane-owned:
 * any other thread changes it through [post], never directly (cohort review
 * 2026-10-25, Android P2-3).
 */
internal class CoreLane(
    private val scope: CoroutineScope,
    private val json: Json,
    private val log: (String) -> Unit,
    /** The devices' links now. */
    val currentLinks: () -> OutputLinks,
    /** One DE1 write ([coffee.crema.ble.De1BleManager.writeCharacteristic]):
     *  target, bytes, the urgent (stop) lane, the ack's upload id, the
     *  write's guard, and a setting write's place. */
    private val writeDe1: suspend (WriteTarget, ByteArray, Boolean, () -> UInt?, (() -> Boolean)?, SettingWriteOrder.Place?) -> Boolean,
    /** One scale write ([coffee.crema.ble.ScaleBleManager.writeCommand]). */
    private val writeScale: suspend (ByteArray) -> Unit,
    /** One grinder write ([coffee.crema.ble.GrinderBleManager.writeCommand]);
     *  false when it failed (the rest of that output's writes are dropped). */
    private val writeGrinder: suspend (ByteArray) -> Boolean = { false },
    /** Whether an automatic apply's setting may still be written, asked just
     *  before its first frame: the switch is on and Brew has the pick. */
    private val mayWriteGrinderSettings: () -> Boolean = { true },
    /** It wasn't: the core frees the grinder's request slot
     *  (`grinder_write_withheld`). */
    private val grinderWriteWithheld: (() -> String)? = null,
    /** A dose-scale write (#665), on the dose scale's own link. */
    private val writeDoseScale: suspend (ByteArray) -> Unit = {},
    /** `Command.ReadState`: read StateInfo and feed it to the core
     *  ([coffee.crema.ble.De1BleManager.readState]). */
    private val readState: suspend () -> Unit = {},
    /** The core's output for a failed profile write of upload [UInt]. */
    private val profileWriteFailed: (UInt) -> String,
    /** The core's output for one MMR write's delivery (a Bengle's
     *  wake-schedule push lands once all its writes did). */
    private val mmrWriteResult: ((ByteArray, Boolean) -> String)? = null,
    /** Report a `De1ShotSettingsWhenIdle` write's outcome to the core
     *  (`shot_settings_write_result`, #847), by the write's token: false when its idle guard held
     *  it, so the core writes it again on the next idle DE1; null when the
     *  write failed or was skipped, and the DE1 may hold it
     *  (`shot_settings_write_unknown`, #1095). */
    private val shotSettingsWriteResult: ((String, Boolean?) -> String)? = null,
    /** The core's final admission of a prepared request at transport entry
     *  (`accept_request`): a machine-state write that carries a token goes
     *  out only if this accepts it, just before the write, and is never
     *  retried (B1-4 review 2). */
    private val acceptRequest: ((String) -> Boolean)? = null,
    /** Debug-build fault injection (DESIGN.md §7): whether to drop a Stop
     *  or a plain requested-state write. [NoFaults] in a shipped build. */
    private val faults: coffee.crema.faults.FaultInjector = coffee.crema.faults.NoFaults,
    /** Tell the person, and the remotes or not, of a command that may not have
     *  reached its device ([LostCommand]). */
    private val tellLost: (text: String, toRemotes: Boolean) -> Unit = { _, _ -> },
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    val dispatcher: CoroutineDispatcher = Dispatchers.Default.limitedParallelism(1),
    /** Sees each output before it applies, on the lane. */
    private val outputSeen: ((CoreOutput) -> Unit)? = null,
    /** A rowless native capture may be sealed by an output with no shot event. */
    private val afterOutputApplied: () -> Unit = {},
) {
    /** Event type → its handlers, in registration order. */
    private val handlers = ConcurrentHashMap<KClass<out Event>, List<(Event) -> Unit>>()

    /** Set by the first applied output; registering after it fails fast. */
    @Volatile
    private var applying = false

    /**
     * The outstanding `Command.Stop` write, if any (issue #15 follow-up). Two
     * rules: at most one is outstanding (the core re-commands every second,
     * but stacking identical Idle bytes behind a wedged op adds nothing), and
     * `Command.CancelStop` cancels it ([cancelStaleStop]) — a stale Idle
     * delivered seconds late is not harmless: it wakes a sleeping machine and
     * kills a steam/flush the user starts right after the shot.
     */
    private val pendingStopWrite = AtomicReference<StopWrite?>(null)

    private class StopWrite(val job: Job, val link: BleLink, val lost: LostCommand)

    /** Bumped by each `Command.Stop`: a requested-state write queued before it
     *  never leaves the queue after it, so a Steam waiting behind an upload
     *  can't overtake the person's Stop on the urgent lane and start (X60). */
    private val stopGeneration = java.util.concurrent.atomic.AtomicInteger(0)

    /** Which profile writes may still go out and be acked (cohort review 2026-10-28, #2 N2). */
    private val profileWrites = ProfileWriteGenerations()

    /** An older write of a setting never lands after a newer one (#1143). */
    private val settingOrder = SettingWriteOrder()

    /** The DE1's last `MachineStateChanged`, and its link: an idle-only
     *  steam-timeout packet (#847) reaches the DE1 only while it is still Idle
     *  when it leaves the BLE queue. */
    @Volatile
    private var machineState: Pair<BleLink, coffee.crema.core.MachineState>? = null

    /**
     * Run [handler] on the lane for every [E] an applied output carries, after
     * the handlers registered before it. Register while the owner is built,
     * before any output applies: a handler added later could miss events
     * already on their way.
     */
    inline fun <reified E : Event> on(noinline handler: (E) -> Unit) =
        register(E::class) { handler(it as E) }

    fun register(type: KClass<out Event>, handler: (Event) -> Unit) {
        check(!applying) { "Core event handler for ${type.simpleName} registered after output began to apply" }
        handlers.merge(type, listOf(handler)) { old, new -> old + new }
    }

    /** Run [block] on the lane, FIFO behind any queued output application.
     *  Every write to lane-owned state from another thread goes through here:
     *  a plain Main-thread write is not ordered against a queued lane task
     *  (cohort review 2026-10-25, Android P2-3). */
    fun post(block: () -> Unit) {
        scope.launch(dispatcher) { block() }
    }

    /**
     * The FFI/BLE seam: a JSON `CoreOutput` string came back from the bridge.
     * Confine ALL event/command application to the lane (review #28): callers
     * arrive from Main, the DE1 manager scope, and the scale manager scope —
     * launches enqueue FIFO per sender onto the single thread, so the
     * handlers' check-then-act state (tickers, pending flags) is
     * single-threaded by construction. The guard also keeps one bad payload
     * from killing the lane.
     *
     * [asked]: what a person asked for with it, to be told if it is lost.
     */
    fun deliver(raw: String, beforeDe1Write: (() -> Boolean)? = null, powerWritten: ((Boolean) -> Unit)? = null, asked: Asked? = null) {
        // The links the core produced this output on, taken now: the lane may
        // run it after one dropped and its device, or another, connected (#1102).
        val links = currentLinks()
        val settle = powerWritten?.let(::PowerSettle)
        scope.launch(dispatcher) {
            runCatching { applyJson(raw, links, beforeDe1Write, settle, asked) }
                .onFailure {
                    log("Core output application failed: ${failureLabel(it)}")
                    settle?.invoke(false)
                }
        }
    }

    /** [deliver] for an output already decoded. */
    fun deliver(output: CoreOutput) {
        val links = currentLinks()
        scope.launch(dispatcher) {
            runCatching { applyOutput(output, links) }
                .onFailure { log("Core output application failed: ${failureLabel(it)}") }
        }
    }

    /**
     * Says once whether an output's machine-state write reached the DE1:
     * false when it has none, or it was dropped or held on the way. For an
     * asker that must know (an MQTT wake or sleep, #827).
     */
    internal class PowerSettle(private val report: (Boolean) -> Unit) {
        private val done = java.util.concurrent.atomic.AtomicBoolean(false)

        operator fun invoke(written: Boolean) {
            if (done.compareAndSet(false, true)) report(written)
        }
    }

    /**
     * Call the core with [block] on the lane and apply its output there at
     * once, logging (not throwing) on failure; then run [then] on the lane.
     *
     * The call waits its turn behind the work already on the lane, so the
     * outputs apply in the order the core made them (#1256). Were it made on
     * the caller and only its output queued, a lane block that calls the core
     * and applies at once (a tick, the connect sweep) could apply its newer
     * output first, and an older settings packet would land last. [block]
     * runs on the lane: it reads nothing that only the Main thread may.
     * [then] is for a caller that reads the core once the call was made, and
     * [asked] as for [deliver].
     */
    fun route(label: String, then: (() -> Unit)? = null, asked: Asked? = null, block: () -> String) {
        val links = currentLinks() // as asked: a later link gets none of it
        scope.launch(dispatcher) {
            runCatching { block() }
                .onFailure { log("$label failed: ${it.message}") }
                .onSuccess { raw ->
                    runCatching { applyJson(raw, links, asked = asked) }
                        .onFailure { log("Core output application failed: ${failureLabel(it)}") }
                }
            then?.let { runCatching(it).onFailure { log("$label: ${failureLabel(it)}") } }
        }
    }

    /** Apply [raw] now, on the caller — which must already be on the lane.
     *  [links]: those the core produced it on, taken before the call. */
    fun applyJson(raw: String, links: OutputLinks, beforeDe1Write: (() -> Boolean)? = null, settle: PowerSettle? = null, asked: Asked? = null) {
        val output: CoreOutput = runCatching {
            json.decodeFromString(CoreOutput.serializer(), raw)
        }.getOrElse {
            log("JSON parse error: ${failureLabel(it)}")
            settle?.invoke(false)
            return
        }
        applyOutput(output, links, beforeDe1Write, settle, asked)
    }

    /** Apply [output] now, on the caller — which must already be on the lane.
     *  [links]: those the core produced it on; its writes go only to them,
     *  and its state reports say nothing of a later one. */
    fun applyOutput(output: CoreOutput, links: OutputLinks, beforeDe1Write: (() -> Boolean)? = null, settle: PowerSettle? = null, asked: Asked? = null) {
        applying = true
        outputSeen?.invoke(output)
        output.events.forEach { event ->
            if (event is Event.MachineStateChanged) machineState = links.de1 to event.content.state
            handlers[event::class]?.forEach { it(event) }
        }
        // DE1 writes of one output go out IN ORDER on one coroutine (cohort
        // review 02 P2-2): a write retried after a failure must not land
        // after the writes that followed it — an Idle bounce retried behind
        // its Espresso would stop the shot that just started, and a retried
        // profile frame would arrive out of order. Scale writes are another
        // device and keep their own coroutines.
        // A stop and its cancel run in their order in the output, on the
        // urgent lane, apart from the ordered batch: the core says which write
        // is a stop, so the shell never guesses it from its own state.
        output.commands.forEach { command ->
            when (command) {
                Command.Stop -> executeStop(links.de1)
                Command.CancelStop -> cancelStaleStop()
                Command.ReadState -> executeReadState(links.de1)
                // Run below, the scale writes on their own, the DE1 writes as
                // one ordered batch. No `else`: a new command must fail the
                // build here, not be dropped.
                is Command.WriteScale, is Command.WriteCharacteristic, is Command.WriteGrinder -> {}
                // The dose scale's writes (#665) run below, on its own link.
                is Command.WriteDoseScale -> {}
            }
        }
        val de1Writes = output.commands.filterIsInstance<Command.WriteCharacteristic>()
        val named = asked?.takeIf { it != Asked.STATE }
        executeScaleWrites("scale", output.commands.filterIsInstance<Command.WriteScale>().map { it.content.data }, links.scale, named, writeScale)
        executeScaleWrites("dose scale", output.commands.filterIsInstance<Command.WriteDoseScale>().map { it.content.data }, links.doseScale, named, writeDoseScale)
        // The grinder's writes are the fragments of one message: in order, one
        // coroutine, each awaited; a failed one drops the rest (the core's
        // first-reading deadline then reports the link dead).
        val grinderWrites = output.commands.filterIsInstance<Command.WriteGrinder>()
        if (grinderWrites.isNotEmpty()) executeGrinderWrites(grinderWrites, links.grinder)
        if (settle != null && de1Writes.none { it.content.target == WriteTarget.De1RequestedState }) settle(false)
        if (de1Writes.isNotEmpty()) executeDe1Writes(de1Writes, startedUploadId(output.events), beforeDe1Write, links.de1, settle, asked)
        afterOutputApplied()
    }

    /** `Command.WriteGrinder`s, in order on one coroutine. */
    private fun executeGrinderWrites(writes: List<Command.WriteGrinder>, link: BleLink) {
        scope.launch(link) {
            if (writes.any { it.content.apply == true } && !mayWriteGrinderSettings()) {
                log("Grinder: setting write held back (the switch is off or the pick changed)")
                grinderWriteWithheld?.let { deliver(it()) }
                return@launch
            }
            for (w in writes) {
                val bytes = w.content.data.map { it.toByte() }.toByteArray()
                val ok = try {
                    writeGrinder(bytes)
                } catch (ce: kotlinx.coroutines.CancellationException) {
                    throw ce
                } catch (e: Exception) {
                    log("Grinder write failed: ${e.message}")
                    false
                }
                if (!ok) break
            }
        }
    }

    /** `Command.ReadState`: a stop not honoured may only have lost its state
     *  report, so read it back. */
    private fun executeReadState(link: BleLink) {
        scope.launch(link) {
            try {
                readState()
            } catch (ce: kotlinx.coroutines.CancellationException) {
                throw ce
            } catch (e: Exception) {
                log("State read failed: ${e.message}")
            }
        }
    }

    /** `Command.Stop`: write Idle now on the urgent lane, unless one is
     *  already queued or in flight on [link]. */
    private fun executeStop(link: BleLink) {
        // Every machine-state write queued before this Stop is dropped as it
        // leaves the queue, even when this Stop rides one already in flight.
        stopGeneration.incrementAndGet()
        if (pendingStopWrite.get()?.let { it.link === link && it.job.isActive } == true) {
            log("Stop write already in flight — not stacking another")
            return
        }
        // A debug build's armed fault drops it here, as a lost write (logged).
        if (faults.dropStop()) return
        val lost = LostCommand(LostCommand.STOP, "DE1", tellLost)
        val job = scope.launch(link) {
            deliverDe1Write(STOP_WRITE, stopWrite = true, lost = lost)
            // On a live link the core sends it again, and says if that fails.
            if (link.ended) lost.settle(stop = true)
        }
        val stop = StopWrite(job, link, lost)
        pendingStopWrite.set(stop)
        stop.job.invokeOnCompletion { pendingStopWrite.compareAndSet(stop, null) }
    }

    /** `Command.CancelStop`, or the machine stopped: cancel any stop write
     *  still queued or waiting on the GATT mutex. Delivered late, that same
     *  Idle byte would wake a sleeping machine or kill a steam/flush the user
     *  starts next (issue #15 follow-up). The core also cancels it when the
     *  link is lost: then the machine may run on, and the person is told. */
    fun cancelStaleStop() {
        pendingStopWrite.getAndSet(null)?.let { stop ->
            if (!stop.job.isActive) return
            val why = kotlinx.coroutines.CancellationException(if (stop.link.ended) "the DE1's link was lost" else "machine already stopped")
            stop.job.cancel(why)
            log("Stale stop write cancelled — ${why.message}")
            if (stop.link.ended) {
                stop.lost.failed(stop.link, why)
                stop.lost.settle(stop = true)
            }
        }
    }

    /**
     * One output's scale writes, for the cup scale or the dose scale (#665),
     * each on its own link: a tap on Tare and the core's own tare at a shot's
     * start alike. Fire-and-forget on [scope]: a failed write (peer dropped,
     * transient stack error) is logged rather than crash the app; the
     * reconnect supervisor handles an actual disconnect on its own. Of one a
     * person [asked] for, they are told.
     */
    private fun executeScaleWrites(device: String, writes: List<List<UByte>>, link: BleLink, asked: Asked?, write: suspend (ByteArray) -> Unit) {
        val lost = asked?.let { LostCommand(it, device, tellLost) }
        val jobs = writes.map { data ->
            // The core hands over the exact bytes as a List<UByte>.
            val bytes = data.map { it.toByte() }.toByteArray()
            scope.launch(link) {
                try {
                    write(bytes)
                    lost?.sent()
                } catch (ce: kotlinx.coroutines.CancellationException) {
                    if (ce is UrgentWriteGate.WritePreempted) lost?.failed(link, ce)
                    throw ce
                } catch (e: Exception) {
                    lost?.failed(link, e)
                    log("${device.replaceFirstChar(Char::uppercase)} write failed: ${e.message}")
                }
            }
        }
        if (lost != null && jobs.isNotEmpty()) scope.launch {
            jobs.joinAll()
            lost.settle()
        }
    }

    /**
     * Write [writes] (the DE1 commands of ONE `CoreOutput`) in order on a single
     * coroutine — each waits for the previous, including its one retry — so a
     * retry can never reorder them (cohort review 02 P2-2; reaprime awaits
     * each write in sequence, de1app runs one FIFO). A failed write is logged
     * and the rest still go out, as before. The BLE manager maps each target
     * to a UUID and writes; a profile header / frame write also gets its
     * synthesized ack. This is the machine-control path (AND5).
     *
     * A setting write is numbered here ([SettingWriteOrder]), so call this in
     * the order of the outputs.
     */
    private fun executeDe1Writes(
        writes: List<Command.WriteCharacteristic>,
        uploadId: UInt?,
        beforeDe1Write: (() -> Boolean)?,
        /** The DE1 link the core produced these writes on. The BLE layer sends
         *  them to no other: a packet built on A carries A's timeout and
         *  settings (#1095). */
        link: BleLink,
        /** Told whether the machine-state write went out. */
        settle: PowerSettle?,
        asked: Asked?,
    ) {
        val batch = writes
        // A start goes with its settings, which the core sends again.
        val request = batch.firstOrNull { it.content.target == WriteTarget.De1RequestedState }
        val asksForState = request != null
        val named = asked?.takeIf { it != Asked.STATE } ?: request?.let { Asked.state(it.content, asked != null) }
        val lost = named?.let { LostCommand(it, "DE1", tellLost) }
        // The profile writes of this output: a header write supersedes every
        // older upload's remaining writes (cohort review 2026-10-28, #2 N2).
        val profileBatch = profileWrites.begin(batch.map { it.content.target }, uploadId)
        if (profileWrites.unnamed(profileBatch)) log(UNNAMED_PROFILE_BATCH_LOG)
        val places = batch.map { settingOrder.place(it.content.target, it.content.data, link, it.content.token) }
        // The Stops so far: a machine-state write of this batch goes only if
        // none comes before it leaves the queue (X60).
        val stops = stopGeneration.get()
        scope.launch(link) {
            executeInOrder(batch.zip(places)) { (c, place) ->
                val profile = profileBatch?.takeIf { isProfileWriteTarget(c.content.target) }
                // A debug build's armed fault drops a plain requested-state
                // write here, as a lost write (logged). A Stop never comes
                // this way: it has its own lane above.
                if (c.content.target == WriteTarget.De1RequestedState && faults.dropRequestedState()) {
                    settle?.invoke(false)
                    return@executeInOrder
                }
                if (profile == null) {
                    val idleOnly = c.content.target == WriteTarget.De1ShotSettingsWhenIdle
                    // The idle guard held it: surely not written.
                    var held = false
                    val admission = c.content.token.takeIf { c.content.target == WriteTarget.De1RequestedState }
                    val inner = if (admission != null) {
                        // A request the core prepared (a wake, a sleep, the
                        // water after a shot): this write's own token, last.
                        { (beforeDe1Write?.invoke() ?: true) && acceptRequest?.invoke(admission) == true }
                    } else if (idleOnly) {
                        // A steam-timeout change (#847): only to a DE1 still
                        // Idle on this link when the write leaves the queue.
                        {
                            ((beforeDe1Write?.invoke() ?: true) &&
                                machineState == (link to coffee.crema.core.MachineState.Idle))
                                .also { held = !it }
                        }
                    } else {
                        beforeDe1Write
                    }
                    // A machine-state write queued before a Stop is dropped (X60).
                    val guard: (() -> Boolean)? = if (c.content.target != WriteTarget.De1RequestedState) {
                        inner
                    } else {
                        {
                            (stopGeneration.get() == stops).also {
                                if (!it) log("Machine-state write ${c.content.data.firstOrNull()} dropped: a Stop came after it")
                            } && (inner?.invoke() ?: true)
                        }
                    }
                    val told = lost.takeIf { !asksForState || c.content.target == WriteTarget.De1RequestedState }
                    val delivered = deliverDe1Write(c, stopWrite = false, beforeDe1Write = guard, place = place, lost = told)
                    if (c.content.target == WriteTarget.De1RequestedState) settle?.invoke(delivered)
                    if (c.content.target == WriteTarget.De1MmrWrite) {
                        val bytes = c.content.data.map { it.toByte() }.toByteArray()
                        // Skipped for a newer write of the register: settled,
                        // not failed, or the core would send the old one again.
                        val settled = delivered || place?.dropped == Drop.SUPERSEDED
                        mmrWriteResult?.let { deliver(it(bytes, settled)) }
                    }
                    // With its link, the core forgot this packet; the same one
                    // may be waiting for its outcome on the next.
                    if (idleOnly && !link.lost) {
                        // Skipped for a newer packet: null, so the core sends
                        // the settings it wants now once more, never these.
                        // Refused by the BLE layer (its link has ended, or it
                        // heard the DE1 leave Idle first): surely not written.
                        val unwritten = held || place?.dropped == Drop.REFUSED
                        val outcome = if (delivered || unwritten) delivered else null
                        c.content.token?.let { token -> shotSettingsWriteResult?.let { deliver(it(token, outcome)) } }
                    }
                    return@executeInOrder
                }
                // Superseded, or an earlier write of this upload failed:
                // nothing more of it reaches the DE1.
                if (!profileWrites.mayWrite(profile)) return@executeInOrder
                val delivered = deliverDe1Write(c, stopWrite = false) {
                    profile.uploadId.takeIf { profileWrites.mayWrite(profile) }
                }
                if (profileWrites.settle(profile, delivered) == ProfileWriteGenerations.Outcome.FAILED) {
                    // Fail the upload now rather than on the ack watchdog.
                    log("Profile write failed — stopping this upload")
                    // Named by its upload: this runs on Main, so a shot start
                    // on the core lane may already have begun a newer upload,
                    // which the core must leave alone (round-2 V3 #1).
                    profile.uploadId?.let { id -> deliver(profileWriteFailed(id)) }
                }
            }
            // The Stop that came after a start took its place.
            if (!asksForState || stopGeneration.get() == stops) lost?.settle()
        }
    }

    /** One DE1 write from [executeDe1Writes]; failures are logged, never thrown.
     *  Returns whether the write reached the DE1. [ackUploadId] names a profile
     *  write's upload for its synthesized ack, null when superseded (see [ProfileWriteGenerations]). */
    private suspend fun deliverDe1Write(
        command: Command.WriteCharacteristic,
        stopWrite: Boolean,
        beforeDe1Write: (() -> Boolean)? = null,
        place: SettingWriteOrder.Place? = null,
        lost: LostCommand? = null,
        ackUploadId: () -> UInt? = { null },
    ): Boolean {
        val bytes = command.content.data
            .map { it.toByte() }
            .toByteArray()
        // Time a stop write, so a field log shows exactly how long the stop
        // took to reach the machine (queue contention, retries, a wedged link
        // all show up here as milliseconds).
        val queuedAt = if (stopWrite) SystemClock.elapsedRealtime() else 0L
        val link = kotlinx.coroutines.currentCoroutineContext()[BleLink] ?: BleLink.Always
        // A failed machine write (e.g. the keep-alive poke as the DE1 drops)
        // must not become an uncaught crash.
        // A write's timeout or preemption arrives as De1WriteFailedException
        // (an IOException, logged here); only the batch's own teardown is a
        // cancellation (cohort review 2026-10-28, Android P2-1).
        return deliverOrLog(
            write = {
                // Stop writes ride the urgent lane (issue #15): they preempt any
                // in-flight non-critical GATT op instead of queuing behind it on
                // the global op mutex.
                val written = writeDe1(command.content.target, bytes, stopWrite, ackUploadId, beforeDe1Write, place)
                if (stopWrite && written) {
                    log("Stop write delivered in ${SystemClock.elapsedRealtime() - queuedAt} ms")
                }
                // Not written on a live link: held back on purpose.
                if (written) lost?.sent() else if (link.ended) lost?.failed(link)
                written
            },
            log = { e ->
                lost?.failed(link, e)
                log(
                    if (stopWrite) {
                        "STOP WRITE FAILED after ${SystemClock.elapsedRealtime() - queuedAt} ms: ${e.message}"
                    } else {
                        "DE1 write failed (${command.content.target}): ${e.message}"
                    },
                )
            },
        )
    }

    internal companion object {
        /**
         * A failure as a log may name it: the exception's class and, for a
         * kotlinx decode, the JSON path. Never the message, which echoes its
         * "JSON input" (a grinder event carries the serial, REVIEW-565).
         */
        fun failureLabel(e: Throwable): String {
            val path = e.message?.let { PATH.find(it)?.groupValues?.get(1) }
            return e.javaClass.simpleName + (path?.let { " at $it" } ?: "")
        }

        /** kotlinx's "at path: $.events[0].content" (its key names, no values). */
        private val PATH = Regex("""at path: (\$[\w.\[\]]*)""")

        /** `Command.Stop`'s write: Idle (`0x02`) to the requested-state
         *  characteristic, the byte the core's own Idle request carries. */
        private val STOP_WRITE = Command.WriteCharacteristic(
            coffee.crema.core.CommandWriteCharacteristicInner(WriteTarget.De1RequestedState, listOf(0x02u)),
        )
    }
}
