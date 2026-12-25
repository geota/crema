package coffee.crema.ui

import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import android.app.Application
import android.os.Looper
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewModelScope
import androidx.test.core.app.ApplicationProvider
import coffee.crema.ble.proxy.RelayKeyLoad
import coffee.crema.ble.proxy.RelayKeyStore
import coffee.crema.core.CremaBridge
import coffee.crema.core.RelayKeys
import coffee.crema.security.FakeKeystore
import org.robolectric.Shadows.shadowOf
import java.io.File
import java.time.Duration

/**
 * Building a real [MainViewModel] under Robolectric (host-built core), the
 * way the activity does, in a chosen persisted proxy role. Only public VM API
 * is used, plus [proxyController], so the MainViewModel breakup can move code
 * between files of this package without breaking the tests built on this.
 */
internal object VmHarness {

    fun app(): Application = ApplicationProvider.getApplicationContext()

    /** Persist the proxy role the VM reads once at construction (`prefs.json`,
     *  read by ProxyController before the async prefs load). */
    fun persistRole(role: String, host: String = "", port: Int = 0) {
        File(app().filesDir, "prefs.json").writeText(
            """{"proxyRole":"$role","proxyPrimaryHost":"$host","proxyPrimaryPort":$port}""",
        )
    }

    /** The keystore every VM's relay key store uses: Robolectric has no
     *  AndroidKeyStore (installed by [build] and [relayStore]). */
    val keystore = FakeKeystore()

    /**
     * The boot the next [build] takes (R12's selector, [AppBoot]): the facade
     * by default, so the tests written for it keep it; a recipe-runner test
     * sets [AppBootKind.Recipes], or null for the selector's own choice.
     * A session that starts as a remote or a replay takes the selector's own
     * choice instead of the facade: only the build switch gives it that (#860).
     * Reset by [end]. Activity-made sessions take the facade too.
     */
    @Volatile var boot: AppBootKind? = AppBootKind.Facade

    init {
        AppBoot.forcedForTest = AppBootKind.Facade
    }

    /** A new factory per call: `AndroidViewModelFactory.getInstance` caches the
     *  first test's Application, whose files dir a later test doesn't use. */
    fun build(store: ViewModelStore): MainViewModel =
        buildWith { ViewModelProvider(store, ViewModelProvider.AndroidViewModelFactory(app()))[MainViewModel::class.java] }

    /** [build], with the ViewModel made by [make] (the session owner's own
     *  provider, say): the same set-up before and the same tracking after. */
    fun buildWith(make: () -> MainViewModel): MainViewModel {
        val owner = recordOwner() ?: UNNAMED
        checkEarlierTestsEnded(owner)
        AppBoot.forcedForTest = boot.takeUnless { it == AppBootKind.Facade && startsAsRemoteOrReplay() }
        RelayKeyStore.backendForTests = keystore
        // One restore per process: a test's last one never outlives it.
        coffee.crema.restore.RestoreEngine.resetForTest()
        settleEnded()
        lockHeldAtBuild = coffee.crema.persist.StoreLock.mutex.isLocked
        return make().also { built += it; ownerOf[it] = owner }
    }

    private const val UNNAMED = "an unnamed test"

    /** The store lock was already held when the last ViewModel was built: not by that one. */
    @Volatile private var lockHeldAtBuild = false

    /** The tests whose ViewModels [awaitEnded] left running since the lock was last reset. */
    private val leftBehind = java.util.concurrent.CopyOnWriteArrayList<String>()

    private fun resetStoreLock() {
        leftBehind.clear()
        coffee.crema.persist.StoreLock.resetForTest()
    }

    /**
     * An earlier test that didn't tear down with [end] fails here, by name.
     * What its ViewModel still ran could lose its next step to Robolectric's
     * looper reset while it held the store lock, and the next test's startup
     * load then waited forever (AdoptionTest and ApplyRemoteShotTest, on CI).
     */
    private fun checkEarlierTestsEnded(owner: String) {
        // One built in a `@Before` has no name, and may be this test's own.
        val earlier = built.filter { ownerOf[it] != owner && ownerOf[it] != UNNAMED }
        if (earlier.isEmpty()) return
        val names = earlier.map { ownerOf[it] }.distinct()
        // Said once: the tests after this one aren't at fault either.
        built.removeAll(earlier.toSet())
        resetStoreLock()
        error("$names left a ViewModel without VmHarness.end(store) in its teardown")
    }

    private fun startsAsRemoteOrReplay(): Boolean = runCatching {
        val prefs = coreJson.parseToJsonElement(File(app().filesDir, "prefs.json").readText()) as JsonObject
        fun value(key: String) = (prefs[key] as? JsonPrimitive)?.content
        value("proxyRole") == "secondary" || value("replayPrimary") == "true"
    }.getOrDefault(false)

    /** The ViewModels built and not yet settled by [settleEnded]. */
    private val built = java.util.concurrent.CopyOnWriteArrayList<MainViewModel>()

    /** The test that built each ViewModel, for the leak check's message. */
    private val ownerOf = java.util.Collections.synchronizedMap(java.util.WeakHashMap<MainViewModel, String>())

    /**
     * A test's teardown (#709): clear [store] (its ViewModels' scopes are
     * cancelled), then wait until every coroutine they ran has finished, so
     * none outlives its test. A cancelled coroutine can still be running: the
     * history store's writes take its lock as [kotlinx.coroutines.NonCancellable]
     * work, and one that lands after the next test opened its stores is
     * refused by the strict save floor, which throws into that test.
     * Every test ends its ViewModels here, not with `store.clear()` alone:
     * work still in flight then never finishes (Robolectric resets the main
     * looper between tests, so its next Main step is lost), and the next
     * [build] waits 10 s for it, moving the main looper's clock 10 s on.
     */
    fun end(store: ViewModelStore) {
        boot = AppBootKind.Facade
        AppBoot.forcedForTest = AppBootKind.Facade
        store.clear()
        idle()
        settleEnded()
        // A parked erase or restore keeps the process-wide lock: not into the next test.
        resetStoreLock()
    }

    private fun job(vm: MainViewModel) = vm.viewModelScope.coroutineContext[kotlinx.coroutines.Job]!!

    /**
     * [vm] keeps a coroutine parked forever on purpose (a test's simulated
     * process kill, which no cancellation reaches): teardown doesn't wait for
     * it. A parked coroutine never saves, so it can't leak into a later test.
     */
    fun abandon(vm: MainViewModel) {
        built.remove(vm)
        // A real kill ends the process, and the StoreLock a parked restore or
        // erase holds goes with it: the next launch's loads mustn't wait on it.
        resetStoreLock()
    }

    /**
     * Wait for every coroutine of the [ended] ViewModels to finish (their
     * queued Main work runs meanwhile, and the main looper's clock moves), up
     * to [timeoutMs]. One that doesn't finish is parked where nothing will
     * resume it (a simulated kill, a looper no test runs); it is reported on
     * stderr with the test that built its ViewModel and left behind. A save
     * one of them still made later would fail with its store's path, which
     * names that test too ([coffee.crema.persist.SaveFloor.admit]).
     */
    private fun awaitEnded(ended: List<MainViewModel>, timeoutMs: Long = 10_000) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (true) {
            // The main looper's clock moves too: a quit's bounded writes wait on
            // it (NonCancellable, so the scope's cancel doesn't end them). The
            // test is over; nothing reads that clock any more.
            advance(50)
            val running = ended.filter { !job(it).isCompleted }
            if (running.isEmpty()) return
            if (System.nanoTime() > deadline) {
                for (vm in running) {
                    leftBehind += ownerOf[vm] ?: UNNAMED
                    System.err.println(
                        "VmHarness: a ViewModel built by ${ownerOf[vm] ?: UNNAMED} still has " +
                            "${job(vm).children.toList()} ${timeoutMs}ms after its test ended; left behind",
                    )
                }
                return
            }
            Thread.sleep(5) // sleep-ok: the poll interval
        }
    }

    /**
     * Before a new ViewModel starts its save session, finish what the ended
     * ones (their store cleared, by an earlier test's teardown) left running:
     * their queued Main work and restores ([settleRestores]), then their queued
     * prefs saves. The new session refuses a save from an old ViewModel, and
     * under strict saves that refusal throws from the old ViewModel's
     * coroutine, failing a later, unrelated test (UncaughtExceptionsBeforeTest
     * in RailSplitTest, FLAKY.md). The prefs saves only wait on the store's
     * lock, on IO, so blocking on them can't deadlock the main thread. A
     * ViewModel still alive (a second one in the same test) is left alone.
     */
    fun settleEnded() {
        val ended = built.filter { !job(it).isActive }
        if (ended.isEmpty()) return
        settleRestores(ended, timeoutMs = 5_000)
        // Every coroutine they ran, NonCancellable writes included (#709).
        awaitEnded(ended)
        for (vm in ended) {
            val settings = MainViewModel::class.java.declaredFields.single { it.type == SettingsController::class.java }
                .apply { isAccessible = true }.get(vm)
            val store = SettingsController::class.java.declaredFields.single { it.type == coffee.crema.settings.SettingsStore::class.java }
                .apply { isAccessible = true }.get(settings) as coffee.crema.settings.SettingsStore
            kotlinx.coroutines.runBlocking { store.awaitSaves() }
        }
        built.removeAll(ended.toSet())
    }

    /** Name the test building this VM for [coffee.crema.persist.SaveFloor.owners]: the
     *  innermost `@Test` method on the stack. */
    private fun recordOwner(): String? {
        val test = Thread.currentThread().stackTrace.firstNotNullOfOrNull { f ->
            runCatching {
                Class.forName(f.className).declaredMethods.firstOrNull { m ->
                    m.name == f.methodName && m.isAnnotationPresent(org.junit.Test::class.java)
                }?.let { "${f.className.substringAfterLast('.')}.${f.methodName}" }
            }.getOrNull()
        } ?: return null
        val owners = coffee.crema.persist.SaveFloor.owners
        owners.addLast(test)
        while (owners.size > 4) owners.pollFirst()
        return test
    }

    /**
     * This device's relay store before the VM is built (the same file and
     * keystore the VM's [ProxyController] will load), with its key: a test pins
     * peers or the saved hub here.
     */
    fun relayStore(): Pair<RelayKeyStore, RelayKeys> {
        RelayKeyStore.backendForTests = keystore
        val store = RelayKeyStore(app().filesDir, RelayKeyStore.deviceBox(keystore))
        val keys = (store.load() as RelayKeyLoad.Ready).keys
        return store to keys
    }

    /** Pin the hub [hubKeys] at 127.0.0.1:[port] in [store] as this remote's saved hub (what pairing leaves). */
    fun pinHub(store: RelayKeyStore, hubKeys: RelayKeys, port: Int, name: String = "Kitchen tablet") {
        val id = hubKeys.deviceId()
        store.pinHub(coffee.crema.ble.proxy.RelayHubPin(id, RelayKeyStore.b64(hubKeys.publicKey()), name, "127.0.0.1", port, pinnedAtMs = 1))
        store.setSavedHub(id)
    }

    /** Run everything due on the main looper (no clock advance). */
    fun idle() = shadowOf(Looper.getMainLooper()).idle()

    /** Advance the main looper's virtual clock by [ms], running what falls due. */
    fun advance(ms: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))

    /**
     * Idle the main looper until [done] holds: for work that crosses a real
     * socket, whose threads post back to Main. A bounded poll on a condition,
     * never a fixed wait behind an assertion. The virtual clock does not move,
     * so no request timeout can fire while this waits.
     */
    fun idleUntil(what: String, timeoutMs: Long = 10_000, done: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (true) {
            idle()
            if (done()) return
            check(System.nanoTime() < deadline) { "Timed out after ${timeoutMs}ms waiting for $what" }
            Thread.sleep(5) // sleep-ok: the poll interval
        }
    }

    /**
     * [idleUntil], moving the main looper's clock [stepMs] on each poll that
     * finds [done] false: for work behind a delay on that clock (a mode
     * switch's radio settle, a re-find, a redial's back-off) that also
     * crosses real threads (sockets, IO) posting back to Main.
     */
    fun advanceUntil(what: String, stepMs: Long = 50, timeoutMs: Long = 10_000, done: () -> Boolean) =
        idleUntil(what, timeoutMs) { done() || advance(stepMs).let { done() } }

    /**
     * [idleUntil] for a remote's link to come up. The link redials after a
     * back-off on the main looper's clock, which [idleUntil] never moves: one
     * failed dial (a busy machine drops a loopback connect now and then) then
     * waited out the whole timeout (#1015). So a wait past [graceMs] moves that
     * clock along with real time, as on a device, and the link dials again. A
     * link that comes up at once moves no clock.
     */
    fun idleUntilLinked(what: String, timeoutMs: Long = 10_000, graceMs: Long = 500, done: () -> Boolean) {
        val start = System.nanoTime()
        var moved = graceMs
        idleUntil(what, timeoutMs) {
            val waited = (System.nanoTime() - start) / 1_000_000
            if (waited > moved) {
                advance(waited - moved)
                moved = waited
            }
            done()
        }
    }

    /**
     * Idle the main looper until [job] (a VM action's coroutine) has finished:
     * every step of it, not a flag it sets on the way. A store's health turns
     * OK inside a lost store's rebuild, before memory's newer rows merge in and
     * are written, so a wait on the health let the test read halfway (#881).
     */
    fun awaitJob(what: String, job: kotlinx.coroutines.Job) {
        idleUntil(what) { job.isCompleted }
        idle() // what it posted to Main as it ended, see [onMain]
    }

    /**
     * Run the suspend call [block] to completion with the main looper running
     * meanwhile, and return its result (or rethrow its failure). For calls
     * that may wait on work posted to Main, such as anything behind
     * `LibraryController.awaitRows` (a backup, a restore's plan): a
     * `runBlocking` on the Robolectric main thread deadlocks there whenever
     * that work hasn't run yet (FLAKY.md, #417).
     *
     * [block] can end on a background thread, just after the looper was idled:
     * what it said is then in the VM's own state, but the screens' copy
     * (`MainViewModel.ui`, collected on Main) still waits for the looper. So
     * the looper idles once more after it.
     */
    @OptIn(kotlinx.coroutines.DelicateCoroutinesApi::class, kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    fun <T> onMain(what: String, timeoutMs: Long = 60_000, block: suspend () -> T): T {
        val job = kotlinx.coroutines.GlobalScope.async(
            kotlinx.coroutines.Dispatchers.Unconfined,
            start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED,
        ) { block() }
        idleUntil(what, timeoutMs) { job.isCompleted }
        idle()
        return job.getCompleted()
    }

    /** [MainViewModel.buildBackupZipBytes], run with [onMain]. */
    fun backupBytes(vm: MainViewModel): ByteArray? = onMain("the backup") { vm.buildBackupZipBytes() }

    /**
     * The shot [id] whole, as a screen loads it (#310 P4a: a row holds no curve).
     * Runs the main looper while it waits, as the load may need it.
     */
    fun whole(vm: MainViewModel, id: String): coffee.crema.history.StoredShot {
        var out: Result<coffee.crema.history.StoredShot?>? = null
        val job = kotlinx.coroutines.GlobalScope.launch(kotlinx.coroutines.Dispatchers.IO) { out = runCatching { vm.loadShot(id) } }
        idleUntil("shot $id to load") { out != null }
        job.cancel()
        return out!!.getOrThrow() ?: error("no shot $id in history")
    }

    /** [whole], or null when history has no such shot. */
    fun wholeOrNull(vm: MainViewModel, id: String): coffee.crema.history.StoredShot? {
        var out: Result<coffee.crema.history.StoredShot?>? = null
        val job = kotlinx.coroutines.GlobalScope.launch(kotlinx.coroutines.Dispatchers.IO) { out = runCatching { vm.loadShot(id) } }
        idleUntil("shot $id to load") { out != null }
        job.cancel()
        return out!!.getOrThrow()
    }

    /** [MainViewModel.shotsJson], with the main looper running while it reads. */
    fun shotsJson(vm: MainViewModel, ids: List<String>? = null): String? {
        var out: Result<String?>? = null
        val job = kotlinx.coroutines.GlobalScope.launch(kotlinx.coroutines.Dispatchers.IO) { out = runCatching { vm.shotsJson(ids) } }
        idleUntil("the export") { out != null }
        job.cancel()
        return out!!.getOrThrow()
    }

    /**
     * A scale reading to the recipe runner, waited for until the core has it.
     * The runner feeds one reading each [RecipeRunController.FEED_INTERVAL_MS]
     * on the main looper's clock, counted from when the core's answer to the
     * last one came back from its real thread. So this waits for that answer,
     * then moves the clock until the runner took this one: a fixed advance can
     * run out while the answer is still on its way, and nothing then moves the
     * clock again (a device's clock always does).
     */
    fun feedRecipe(vm: MainViewModel, role: coffee.crema.core.DeviceRole, g: Float, flow: Float? = null) {
        vm.recipeRun.onReading(role, g, flow)
        settleRecipeFeed(vm)
    }

    /** Until the recipe runner has fed the core what the scales read. The
     *  clock moves only for the runner's spacing, never while it waits on the core. */
    fun settleRecipeFeed(vm: MainViewModel) {
        advance(RecipeRunController.FEED_INTERVAL_MS + 50)
        idleUntil("the runner fed the reading") {
            val runner = vm.recipeRun
            if (!runner.inputTakenForTest && runner.readingWaitsForTest) advance(50)
            !runner.inputTakenForTest && !runner.readingWaitsForTest
        }
        idleUntil("the reading's changes written") { library(vm).recipeInputSettled }
    }

    /** Record the states [vm] asks the DE1 for from here on (its requested-state writes), in order. */
    fun de1Requests(vm: MainViewModel): List<Int> {
        val asked = java.util.concurrent.CopyOnWriteArrayList<Int>()
        val write: suspend (coffee.crema.core.WriteTarget, ByteArray, Boolean, () -> UInt?, (() -> Boolean)?, coffee.crema.ble.SettingWriteOrder.Place?) -> Boolean =
            { target, data, _, _, _, _ ->
                if (target == coffee.crema.core.WriteTarget.De1RequestedState) asked += data[0].toInt()
                true
            }
        CoreLane::class.java.getDeclaredField("writeDe1").apply { isAccessible = true }.set(coreLane(vm), write)
        return asked
    }

    /** The DE1 state byte [vm]'s link reported last, as the BLE manager notes
     *  it before the core is fed; null: none yet on this link. */
    fun linkState(vm: MainViewModel, byte: Int?) {
        val ble = MainViewModel::class.java.declaredFields.single { it.type == coffee.crema.ble.De1BleManager::class.java }
            .apply { isAccessible = true }.get(vm)
        @Suppress("UNCHECKED_CAST")
        (coffee.crema.ble.De1BleManager::class.java.getDeclaredField("reportedStates").apply { isAccessible = true }.get(ble)
            as kotlinx.coroutines.flow.MutableStateFlow<Int?>).value = byte
    }

    /** The VM's [ProxyController], found by type rather than by field name. */
    fun proxyController(vm: MainViewModel): ProxyController {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == ProxyController::class.java }
            ?: error("MainViewModel no longer holds exactly one ProxyController field: update VmHarness.proxyController")
        field.isAccessible = true
        return field.get(vm) as ProxyController
    }

    /** The VM's [CremaBridge] (the host-built core), found by type. */
    fun bridge(vm: MainViewModel): CremaBridge {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == CremaBridge::class.java }
            ?: error("MainViewModel no longer holds exactly one CremaBridge field: update VmHarness.bridge")
        field.isAccessible = true
        return field.get(vm) as CremaBridge
    }

    /** The VM's [ScaleController], found by type. */
    fun scaleController(vm: MainViewModel): ScaleController {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == ScaleController::class.java }
            ?: error("MainViewModel no longer holds exactly one ScaleController field: update VmHarness.scaleController")
        field.isAccessible = true
        return field.get(vm) as ScaleController
    }

    /** The VM's [CoreLane], found by type. */
    fun coreLane(vm: MainViewModel): CoreLane {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == CoreLane::class.java }
            ?: error("MainViewModel no longer holds exactly one CoreLane field: update VmHarness.coreLane")
        field.isAccessible = true
        return field.get(vm) as CoreLane
    }

    /** The VM's [GuidedBrewController], found by type. */
    fun guidedBrew(vm: MainViewModel): GuidedBrewController {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == GuidedBrewController::class.java }
            ?: error("MainViewModel no longer holds exactly one GuidedBrewController field: update VmHarness.guidedBrew")
        field.isAccessible = true
        return field.get(vm) as GuidedBrewController
    }

    /** The VM's [LibraryController], found by type. */
    /** The history's rows, newest first: the store's (#310 A3b). The UI state holds no list of them. */
    fun rows(vm: MainViewModel): List<coffee.crema.history.ShotRow> = library(vm).historyRows()

    /** The run record [id] as the store holds it, or null. */
    fun truthRun(vm: MainViewModel, id: String): String? =
        kotlinx.coroutines.runBlocking { library(vm).historyStoreForTest.runJson(id) }

    /** Every id the VM's history store holds on its truth file: `history.db` on stage 2, `shots.db` on stage 1 (#482). */
    fun truthIds(vm: MainViewModel): Set<String> = library(vm).historyStoreForTest.truthIdsForTest()

    /** [key] of [id]'s row as the VM's history store holds it on its truth file, or null (#482): by the app's field names, whichever shape holds the row (the core's, #1262, or the flat one). */
    fun truthField(vm: MainViewModel, id: String, key: String): String? =
        library(vm).historyStoreForTest.truthRowJsonForTest(id)?.let { raw ->
            val shot = coffee.crema.history.HistoryTables(coreJson).decodeRow(raw).shot.copy(samples = emptyList(), profile = null, brewSeries = null)
            coreJson.encodeToJsonElement(coffee.crema.history.StoredShot.serializer(), shot).jsonObject[key]?.jsonPrimitive?.content
        }

    fun library(vm: MainViewModel): LibraryController {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == LibraryController::class.java }
            ?: error("MainViewModel no longer holds exactly one LibraryController field: update VmHarness.library")
        field.isAccessible = true
        return field.get(vm) as LibraryController
    }

    /**
     * Until what shots take from their bags has landed: a weight changes with
     * the row's write (X70). That write ends on IO, perhaps just after the
     * looper was idled, and the screens' copy ([MainViewModel.ui]) then still
     * shows the weight before it: so the looper idles once more, as in [onMain].
     */
    fun settleBags(vm: MainViewModel) {
        idleUntil("the bags") { library(vm).bagsSettledForTest }
        idle()
    }

    /** The VM's [MachineSessionController], found by type. */
    fun session(vm: MainViewModel): MachineSessionController {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == MachineSessionController::class.java }
            ?: error("MainViewModel no longer holds exactly one MachineSessionController field: update VmHarness.session")
        field.isAccessible = true
        return field.get(vm) as MachineSessionController
    }

    /** What History's lists read the index through ([MainViewModel.historyIndexReads]), for a test to take away and give back. */
    @Suppress("UNCHECKED_CAST")
    fun indexReads(vm: MainViewModel) =
        coffee.crema.history.HistoryStore::class.java.getDeclaredField("reads").apply { isAccessible = true }
            .get(library(vm).historyStoreForTest) as kotlinx.coroutines.flow.MutableStateFlow<coffee.crema.history.HistoryIndexReads?>

    /** The VM's [MaintenanceController], found by type. */
    fun maintenance(vm: MainViewModel): MaintenanceController {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == MaintenanceController::class.java }
            ?: error("MainViewModel no longer holds exactly one MaintenanceController field: update VmHarness.maintenance")
        field.isAccessible = true
        return field.get(vm) as MaintenanceController
    }

    /** The VM's [RemoteConfigController], found by type. */
    fun remoteConfig(vm: MainViewModel): RemoteConfigController {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == RemoteConfigController::class.java }
            ?: error("MainViewModel no longer holds exactly one RemoteConfigController field: update VmHarness.remoteConfig")
        field.isAccessible = true
        return field.get(vm) as RemoteConfigController
    }

    /** The remote → standalone leave waiting on the T6 answer, or null. */
    fun pendingLeave(vm: MainViewModel): Any? =
        RemoteConfigController::class.java.getDeclaredField("pendingLeave").apply { isAccessible = true }.get(remoteConfig(vm))

    /** Drop the pending leave, as a switch that cancelled it would. */
    fun dropPendingLeave(vm: MainViewModel) {
        RemoteConfigController::class.java.getDeclaredField("pendingLeave").apply { isAccessible = true }.set(remoteConfig(vm), null)
    }

    /** Hand [raw] (a `CoreOutput`) to the VM's core lane the way the BLE
     *  managers do: it applies there, after whatever is already queued. */
    fun deliverCoreOutput(vm: MainViewModel, raw: String) = coreLane(vm).deliver(raw)

    /** Apply [raw] (a `CoreOutput`) on the calling thread, as a task already
     *  on the core lane would. */
    fun applyCoreOutput(vm: MainViewModel, raw: String) = coreLane(vm).applyJson(raw)

    /** The VM's core reads `GhcInfo` 0 (no GHC): the machine takes app starts
     *  (the start policy, #653), and the UI state says so. Without it the
     *  policy is `Unknown`, which fails closed: Brew shows the press prompt
     *  and the core refuses every start. */
    fun appStart(vm: MainViewModel) {
        val reply = ByteArray(20).also { it[1] = 0x80.toByte(); it[2] = 0x38; it[3] = 0x1C }
        deliverCoreOutput(vm, bridge(vm).onNotification(coffee.crema.core.NotificationSource.DE1_MMR_READ, reply, 0uL))
        drainCoreLane(vm)
        idle()
    }

    /** Wait for every task already queued on the VM's single-threaded core
     *  lane (it runs FIFO, so a no-op queued now runs after them). */
    /** Let a cup call settle (#662): it runs on the core lane, then posts the
     *  next cup to the UI state. */
    fun settleCup(vm: MainViewModel) {
        idle()
        drainCoreLane(vm)
        idle()
        drainCoreLane(vm)
        idle()
    }

    fun drainCoreLane(vm: MainViewModel) {
        val lane = coreLane(vm).dispatcher
        repeat(3) { kotlinx.coroutines.runBlocking(lane) {} }
    }

    /** Idle the main looper until the VM's async prefs load has hydrated
     *  the UI, so a later setter isn't overwritten by it. Not the launch's
     *  connect sweep: that runs after the prefs mark themselves loaded, behind
     *  the cup seed (IO); a test that reads the links waits for
     *  [awaitStartupLoaded] (#938). */
    fun awaitPrefsLoaded(vm: MainViewModel) {
        // The history loads apart from the prefs since #310 P3a; tests that read
        // both after this wait for both, as they loaded in one chain before.
        awaitLoad("the prefs load", LOAD_TIMEOUT_MS) {
            mapOf("prefs" to prefsLoaded(vm), "history" to vm.historyLoad.isCompleted)
        }
    }

    /** Whether the VM's startup prefs load has hydrated the UI ([SettingsController.loaded]). */
    fun prefsLoaded(vm: MainViewModel): Boolean = settings(vm).loaded

    /** The VM's [SettingsController], found by type. */
    fun settings(vm: MainViewModel): SettingsController {
        val field = MainViewModel::class.java.declaredFields.singleOrNull { it.type == SettingsController::class.java }
            ?: error("MainViewModel no longer holds exactly one SettingsController field: update VmHarness.settings")
        field.isAccessible = true
        return field.get(vm) as SettingsController
    }

    /** Wait for the whole startup load (library, prefs, custom profiles, …):
     *  [awaitPrefsLoaded] returns before the custom profiles load, which would
     *  overwrite a profile a test saves in that window, and before the load's
     *  own push of the desired profile. */
    fun awaitStartupLoaded(vm: MainViewModel, timeoutMs: Long = LOAD_TIMEOUT_MS) {
        awaitLoad("the startup load", timeoutMs) {
            mapOf(
                "startup" to vm.startupLoad.isCompleted,
                "history" to vm.historyLoad.isCompleted,
                "accounts" to vm.ownStateLoads.all { it.isCompleted },
                "recipe recovery" to (vm.recipeBootRecovery?.isCompleted != false),
            )
        }
    }

    /** A load takes well under a second (about two with the JVM throttled), but
     *  one timed out after 10 s on CI and never again. Longer than any stall of
     *  a runner, and shorter than the build's 3-minute hang watch. */
    private const val LOAD_TIMEOUT_MS = 60_000L

    /** [idleUntil] every one of [parts] is done. Past 10 s it says on stderr, once,
     *  what it still waits for, so a load that is only slow leaves a trace; one
     *  that never ends fails with the same. */
    private fun awaitLoad(what: String, timeoutMs: Long, parts: () -> Map<String, Boolean>) {
        val start = System.nanoTime()
        var told = false
        fun waitingFor() = "$what still waits for ${parts().filterValues { !it }.keys} after " +
            "${(System.nanoTime() - start) / 1_000_000}ms, store lock held: ${coffee.crema.persist.StoreLock.mutex.isLocked} " +
            "(when this ViewModel was built: $lockHeldAtBuild; ended but still running: $leftBehind), threads in the app:\n" +
            Thread.getAllStackTraces().filter { (t, stack) -> t != Thread.currentThread() && stack.any { it.className.startsWith("coffee.crema.") } }
                .entries.joinToString("\n") { (t, stack) -> "\"${t.name}\" ${t.state}\n" + stack.joinToString("\n") { "    at $it" } }
        try {
            idleUntil(what, timeoutMs) {
                if (!told && System.nanoTime() - start > 10_000_000_000) {
                    told = true
                    System.err.println("VmHarness: ${waitingFor()}")
                }
                parts().values.all { it }
            }
        } catch (e: IllegalStateException) {
            throw IllegalStateException("${e.message}: ${waitingFor()}", e)
        }
    }

    /** The VM's own state: what it persists (the screens see [MainViewModel.ui]). */
    fun ownState(vm: MainViewModel): MainUiState = vm.ownState.value

    /**
     * Run [block] with the startup load (library, prefs, …) of every VM built
     * in it held until [block] completes `release`, so a test can act before
     * the prefs load: unheld, the load can finish inside the constructor.
     */
    fun holdingStartupLoad(block: (release: kotlinx.coroutines.CompletableDeferred<Unit>) -> Unit) {
        val release = kotlinx.coroutines.CompletableDeferred<Unit>()
        MainViewModel.holdStartupLoad = release
        try {
            block(release)
        } finally {
            MainViewModel.holdStartupLoad = null
            release.complete(Unit)
        }
    }

    /** The VM's event log, newest first. */
    fun log(vm: MainViewModel): List<String> = vm.liveStore.value.eventLog

    /**
     * Restore [backup] and wait until the restore has finished. It runs in
     * its own coroutine whose saves post back to Main, so one idle() can
     * return halfway and let the rest land after the test's next step (a
     * reset whose values the restore then puts back, say). Its last step
     * says "Restored …".
     */
    /**
     * Before a test's teardown: let [vms]' running restores finish, so none
     * resumes in a later test after its stores reset (the strict SaveFloor
     * would throw into that test's runTest, #532 CI). A restore a test holds
     * on purpose (a kill hook) is left after [timeoutMs]; its scope's
     * cancellation ends it.
     */
    fun settleRestores(vms: List<MainViewModel>, timeoutMs: Long = 10_000) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (vms.any { it.restoreRunning } && System.nanoTime() < deadline) {
            idle()
            Thread.sleep(5) // sleep-ok: the poll interval
        }
        idle()
    }

    /** How many "Restored …" messages [vm] has shown: a confirmed run's last word. */
    fun restoredCount(vm: MainViewModel): Int = vm.ui.value.userMessages.count { it.startsWith("Restored ") }

    /**
     * Wait for [vm]'s confirmed restore to run to its end, past the rows a
     * test waits for: the singletons (maintenance, settings) save after them,
     * and a run left going lands its saves in a later test, whose strict
     * SaveFloor throws into that test's runTest (#530, FLAKY.md).
     */
    fun awaitRestored(vm: MainViewModel, before: Int) = try {
        idleUntil("the restore's end") { restoredCount(vm) > before }
    } catch (e: IllegalStateException) {
        throw IllegalStateException("${e.message}; said ${vm.ui.value.userMessages.takeLast(4)}", e)
    }

    fun restore(vm: MainViewModel, backup: ByteArray, mode: MainViewModel.RestoreMode = MainViewModel.RestoreMode.MERGE) {
        fun restored() = vm.ui.value.userMessages.count { it.startsWith("Restored ") }
        val before = restored()
        onMain("the restore's plan") { vm.restoreBackupBytes(backup, mode) }
        try {
            idleUntil("the restore") { restored() > before }
        } catch (e: IllegalStateException) {
            throw IllegalStateException("${e.message}; said ${vm.ui.value.userMessages.takeLast(3)}, report ${vm.ui.value.restoreReport}", e)
        }
    }
}
